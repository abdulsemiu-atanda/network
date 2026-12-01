use redis::{Commands, Connection, ExistenceCheck, SetExpiry, SetOptions};

use super::errors::NetworkError;

const DEFAULT_EXPIRY_SECONDS: u64 = 600;

/// Namespaced Redis key/value client.
///
/// Keys are prefixed as `{namespace}:{key}` to reduce collisions between
/// different services or resource groups sharing the same Redis instance.
pub struct RedisClient {
  connection: Connection,
  namespace: String,
}

impl RedisClient {
  /// Creates a new namespaced Redis client.
  pub fn new(connection: Connection, namespace: String) -> Self {
    Self { connection, namespace }
  }

  /// Builds a namespaced Redis key.
  pub fn redis_key(&self, key: &str) -> String {
    format!("{}:{}", self.namespace, key)
  }

  /// Retrieves a key value if it exists.
  pub fn retrieve(&mut self, key: &str) -> Result<Option<String>, NetworkError> {
    Ok(self.connection.get(self.redis_key(key))?)
  }

  /// Inserts a value with either a custom expiry or a default of 600 seconds.
  pub fn insert(&mut self, key: &str, value: &str, expiry: Option<u64>) -> Result<(), NetworkError> {
    let expiry = validated_expiry(expiry)?;

    Ok(self.connection.set_ex(self.redis_key(key), value, expiry)?)
  }

  /// Inserts a value only if the key does not already exist, returning whether it was inserted.
  /// Expiry follows the same rules as [`RedisClient::insert`].
  ///
  /// The existence check and the write are a single `SET NX`, so when several callers race for the
  /// same key exactly one of them gets `true`. Calling [`RedisClient::retrieve`] and then
  /// [`RedisClient::insert`] gives no such guarantee, which matters when the key guards something
  /// that must happen at most once, such as accepting a request nonce or taking a lock.
  pub fn insert_if_absent(&mut self, key: &str, value: &str, expiry: Option<u64>) -> Result<bool, NetworkError> {
    let options = SetOptions::default()
      .conditional_set(ExistenceCheck::NX)
      .with_expiration(SetExpiry::EX(validated_expiry(expiry)?));
    let inserted: Option<String> = self.connection.set_options(self.redis_key(key), value, options)?;

    Ok(inserted.is_some())
  }

  /// Deletes a key from Redis.
  pub fn delete(&mut self, key: &str) -> Result<(), NetworkError> {
    Ok(self.connection.del(self.redis_key(key))?)
  }
}

fn validated_expiry(expiry: Option<u64>) -> Result<u64, NetworkError> {
  match expiry.unwrap_or(DEFAULT_EXPIRY_SECONDS) {
    0 => Err(NetworkError::InvalidInput("expiry must be greater than zero")),
    expiry => Ok(expiry),
  }
}
