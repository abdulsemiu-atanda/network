use reqwest::{Client, Method, RequestBuilder, Response, header::HeaderMap};
use serde::Serialize;

use super::errors::NetworkError;

struct BasicAuth {
  username: String,
  password: String,
}

/// Minimal REST client wrapper built on top of `reqwest::Client`.
///
/// `base_url` and endpoint paths are normalized so callers can pass values with
/// or without leading/trailing slashes.
pub struct RestClient {
  /// Base URL used for all outgoing requests.
  pub base_url: String,
  /// Underlying `reqwest` client used to execute requests.
  pub client: Client,
  credentials: Option<BasicAuth>,
}

impl RestClient {
  /// Creates a new client with a configured user-agent string.
  pub fn new(base_url: String, user_agent: String) -> Self {
    Self {
      base_url,
      client: Client::builder()
        .user_agent(user_agent)
        .build()
        .unwrap_or(Client::new()),
      credentials: None,
    }
  }

  /// Basic auth against a password-only upstream, which is how Faktory guards its Web UI:
  /// the username is ignored, only the password is checked.
  pub fn with_credentials(self, password: String) -> Self {
    self.with_basic_auth(String::new(), password)
  }

  /// Sends HTTP basic auth on every request.
  pub fn with_basic_auth(mut self, username: String, password: String) -> Self {
    self.credentials = Some(BasicAuth { username, password });

    self
  }

  fn request_with_headers(&self, request: RequestBuilder, headers: Option<HeaderMap>) -> RequestBuilder {
    let request = match &self.credentials {
      Some(BasicAuth { username, password }) => request.basic_auth(username, Some(password)),
      None => request,
    };

    if let Some(headers) = headers {
      request.headers(headers)
    } else {
      request
    }
  }

  fn build_url(&self, endpoint: &str) -> String {
    format!(
      "{base_url}/{endpoint}",
      base_url = self.base_url.trim_end_matches('/'),
      endpoint = endpoint.trim_start_matches('/')
    )
  }

  async fn send_request(
    &self,
    method: Method,
    endpoint: &str,
    headers: Option<HeaderMap>,
  ) -> Result<Response, NetworkError> {
    let url = self.build_url(endpoint);
    let request = self.request_with_headers(self.client.request(method, url), headers);

    Ok(request.send().await?)
  }

  async fn send_request_with_payload(
    &self,
    method: Method,
    endpoint: &str,
    headers: Option<HeaderMap>,
    payload: impl Serialize,
  ) -> Result<Response, NetworkError> {
    let url = self.build_url(endpoint);
    let request = self.request_with_headers(self.client.request(method, url).json(&payload), headers);

    Ok(request.send().await?)
  }

  /// Sends a `POST` request with a JSON payload.
  pub async fn post(
    &self,
    endpoint: &str,
    headers: Option<HeaderMap>,
    payload: impl Serialize,
  ) -> Result<Response, NetworkError> {
    self
      .send_request_with_payload(Method::POST, endpoint, headers, payload)
      .await
  }

  /// Sends a `PATCH` request with a JSON payload.
  pub async fn patch(
    &self,
    endpoint: &str,
    headers: Option<HeaderMap>,
    payload: impl Serialize,
  ) -> Result<Response, NetworkError> {
    self
      .send_request_with_payload(Method::PATCH, endpoint, headers, payload)
      .await
  }

  /// Sends a `PUT` request with a JSON payload.
  pub async fn put(
    &self,
    endpoint: &str,
    headers: Option<HeaderMap>,
    payload: impl Serialize,
  ) -> Result<Response, NetworkError> {
    self
      .send_request_with_payload(Method::PUT, endpoint, headers, payload)
      .await
  }

  /// Sends a `GET` request.
  pub async fn get(&self, endpoint: &str, headers: Option<HeaderMap>) -> Result<Response, NetworkError> {
    self.send_request(Method::GET, endpoint, headers).await
  }

  /// Sends a `DELETE` request.
  pub async fn delete(&self, endpoint: &str, headers: Option<HeaderMap>) -> Result<Response, NetworkError> {
    self.send_request(Method::DELETE, endpoint, headers).await
  }

  /// Relays a request as it arrived, with any method and a raw body, for proxying.
  pub async fn forward(
    &self,
    method: Method,
    endpoint: &str,
    headers: Option<HeaderMap>,
    body: Vec<u8>,
  ) -> Result<Response, NetworkError> {
    let url = self.build_url(endpoint);
    let request = self.request_with_headers(self.client.request(method, url).body(body), headers);

    Ok(request.send().await?)
  }
}

#[cfg(test)]
mod tests {
  use super::RestClient;
  use httpmock::prelude::*;
  use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
  use serde_json::json;

  #[test]
  fn build_url_normalizes_leading_and_trailing_slashes() {
    let cases = [
      ("http://localhost:3000", "users", "http://localhost:3000/users"),
      ("http://localhost:3000/", "users", "http://localhost:3000/users"),
      ("http://localhost:3000", "/users", "http://localhost:3000/users"),
      ("http://localhost:3000/", "/users", "http://localhost:3000/users"),
      (
        "http://localhost:3000/",
        "users?limit=10",
        "http://localhost:3000/users?limit=10",
      ),
      ("http://localhost:3000", "", "http://localhost:3000/"),
    ];

    for (base_url, endpoint, expected) in cases {
      let client = RestClient::new(base_url.to_string(), "network-tests".to_string());
      assert_eq!(client.build_url(endpoint), expected);
    }
  }

  #[tokio::test]
  async fn post_sends_headers_and_json_body() {
    let server = MockServer::start();
    let post_mock = server.mock(|when, then| {
      when
        .method(POST)
        .path("/v1/items")
        .header("x-request-id", "abc-123")
        .json_body_obj(&json!({ "name": "widget" }));
      then.status(200);
    });

    let mut headers = HeaderMap::new();
    headers.insert(
      HeaderName::from_static("x-request-id"),
      HeaderValue::from_static("abc-123"),
    );

    let client = RestClient::new(server.base_url(), "network-tests".to_string());
    let response = client
      .post("/v1/items", Some(headers), json!({ "name": "widget" }))
      .await
      .expect("post request should succeed");

    assert_eq!(response.status(), 200);
    post_mock.assert();
  }

  #[tokio::test]
  async fn patch_sends_json_body() {
    let server = MockServer::start();
    let patch_mock = server.mock(|when, then| {
      when
        .method("PATCH")
        .path("/v1/items/1")
        .json_body_obj(&json!({ "name": "updated" }));
      then.status(200);
    });

    let client = RestClient::new(server.base_url(), "network-tests".to_string());
    let response = client
      .patch("v1/items/1", None, json!({ "name": "updated" }))
      .await
      .expect("patch request should succeed");

    assert_eq!(response.status(), 200);
    patch_mock.assert();
  }

  #[tokio::test]
  async fn put_sends_json_body() {
    let server = MockServer::start();
    let put_mock = server.mock(|when, then| {
      when
        .method(PUT)
        .path("/v1/items/2")
        .json_body_obj(&json!({ "name": "replacement" }));
      then.status(200);
    });

    let client = RestClient::new(format!("{}/", server.base_url()), "network-tests".to_string());
    let response = client
      .put("/v1/items/2", None, json!({ "name": "replacement" }))
      .await
      .expect("put request should succeed");

    assert_eq!(response.status(), 200);
    put_mock.assert();
  }

  #[tokio::test]
  async fn get_sends_query_parameters() {
    let server = MockServer::start();
    let get_mock = server.mock(|when, then| {
      when.method(GET).path("/v1/items").query_param("limit", "5");
      then.status(200);
    });

    let client = RestClient::new(server.base_url(), "network-tests".to_string());
    let response = client
      .get("v1/items?limit=5", None)
      .await
      .expect("get request should succeed");

    assert_eq!(response.status(), 200);
    get_mock.assert();
  }

  #[tokio::test]
  async fn get_sends_optional_headers() {
    let server = MockServer::start();
    let get_mock = server.mock(|when, then| {
      when.method(GET).path("/v1/items").header("x-api-key", "test-key");
      then.status(200);
    });

    let mut headers = HeaderMap::new();
    headers.insert(
      HeaderName::from_static("x-api-key"),
      HeaderValue::from_static("test-key"),
    );

    let client = RestClient::new(server.base_url(), "network-tests".to_string());
    let response = client
      .get("/v1/items", Some(headers))
      .await
      .expect("get request should succeed");

    assert_eq!(response.status(), 200);
    get_mock.assert();
  }

  #[tokio::test]
  async fn delete_calls_delete_endpoint() {
    let server = MockServer::start();
    let delete_mock = server.mock(|when, then| {
      when.method(DELETE).path("/v1/items/3").header("x-request-id", "req-3");
      then.status(204);
    });

    let mut headers = HeaderMap::new();
    headers.insert(
      HeaderName::from_static("x-request-id"),
      HeaderValue::from_static("req-3"),
    );

    let client = RestClient::new(server.base_url(), "network-tests".to_string());
    let response = client
      .delete("v1/items/3", Some(headers))
      .await
      .expect("delete request should succeed");

    assert_eq!(response.status(), 204);
    delete_mock.assert();
  }

  #[tokio::test]
  async fn forward_relays_method_and_raw_body() {
    let server = MockServer::start();
    let forward_mock = server.mock(|when, then| {
      when
        .method(POST)
        .path("/retries")
        .query_param("page", "2")
        .header("content-type", "application/x-www-form-urlencoded")
        .body("action=retry");
      then.status(200).body("retried");
    });

    let mut headers = HeaderMap::new();
    headers.insert(
      HeaderName::from_static("content-type"),
      HeaderValue::from_static("application/x-www-form-urlencoded"),
    );

    let client = RestClient::new(server.base_url(), "network-tests".to_string());
    let response = client
      .forward(
        reqwest::Method::POST,
        "retries?page=2",
        Some(headers),
        b"action=retry".to_vec(),
      )
      .await
      .expect("forward request should succeed");

    assert_eq!(response.status(), 200);
    forward_mock.assert();
  }

  #[tokio::test]
  async fn with_credentials_sends_password_only_basic_auth() {
    let server = MockServer::start();
    // base64 of ":secret"
    let get_mock = server.mock(|when, then| {
      when.method(GET).path("/").header("authorization", "Basic OnNlY3JldA==");
      then.status(200);
    });

    let client = RestClient::new(server.base_url(), "network-tests".to_string()).with_credentials("secret".into());
    let response = client.get("", None).await.expect("get request should succeed");

    assert_eq!(response.status(), 200);
    get_mock.assert();
  }
}
