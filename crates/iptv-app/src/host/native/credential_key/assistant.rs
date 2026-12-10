//! Assistant credentials use a dedicated platform keyring record.

use iptv_sync::AssistantKey;
#[cfg(not(feature = "test-support"))]
use zeroize::Zeroizing;

use iptv_runtime::assistant::AssistantError;

pub(crate) async fn load() -> Result<Option<AssistantKey>, AssistantError> {
    blocking(platform::load).await
}

pub(crate) async fn save(
    key: AssistantKey,
    admitted: impl FnOnce() -> bool + Send + 'static,
) -> Result<(), AssistantError> {
    blocking(move || {
        if admitted() {
            platform::save(key)
        } else {
            Err(AssistantError::Library)
        }
    })
    .await
}

pub(crate) async fn remove(
    admitted: impl FnOnce() -> bool + Send + 'static,
) -> Result<(), AssistantError> {
    blocking(move || {
        if admitted() {
            platform::remove()
        } else {
            Err(AssistantError::Locked)
        }
    })
    .await
}

async fn blocking<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, AssistantError> + Send + 'static,
) -> Result<T, AssistantError> {
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(|_| AssistantError::CredentialStore)?
}

#[cfg(not(feature = "test-support"))]
fn parse(bytes: Zeroizing<Vec<u8>>) -> Result<AssistantKey, AssistantError> {
    AssistantKey::new(bytes).ok_or(AssistantError::InvalidKey)
}

#[cfg(all(
    not(feature = "test-support"),
    any(target_os = "linux", target_os = "macos", target_os = "ios", windows)
))]
mod platform {
    use super::{AssistantError, AssistantKey, Zeroizing, parse};

    #[cfg(target_os = "linux")]
    use super::super::linux::Entry;
    #[cfg(not(target_os = "linux"))]
    use keyring::Entry;

    fn entry() -> Result<Entry, AssistantError> {
        Entry::new(
            "org.iptv-rs.assistant",
            "model-api-key-v1",
            #[cfg(target_os = "linux")]
            "Patina assistant API key".to_owned(),
        )
        .map_err(|_| AssistantError::CredentialStore)
    }

    pub(super) fn load() -> Result<Option<AssistantKey>, AssistantError> {
        match entry()?.get_secret() {
            Ok(bytes) => parse(Zeroizing::new(bytes)).map(Some),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(AssistantError::CredentialStore),
        }
    }

    pub(super) fn save(key: AssistantKey) -> Result<(), AssistantError> {
        entry()?
            .set_secret(key.expose().as_bytes())
            .map_err(|_| AssistantError::CredentialStore)
    }

    pub(super) fn remove() -> Result<(), AssistantError> {
        let entry = entry()?;
        #[cfg(target_os = "linux")]
        let result = entry.delete_secret();
        #[cfg(not(target_os = "linux"))]
        let result = entry.delete_credential();
        match result {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(AssistantError::CredentialStore),
        }
    }
}

#[cfg(all(target_os = "android", not(feature = "test-support")))]
mod platform {
    use super::super::assistant_android::call;
    use super::{AssistantError, AssistantKey, Zeroizing, parse};
    use jni::objects::{JByteArray, JValue};

    pub(super) fn load() -> Result<Option<AssistantKey>, AssistantError> {
        let mut payload = call(|env, class| {
            let raw = env.call_static_method(class, "load", "()[B", &[])?.l()?;
            let raw = JByteArray::from(raw);
            let bytes = Zeroizing::new(env.convert_byte_array(&raw)?);
            let count = bytes.len();
            env.set_byte_array_region(&raw, 0, &vec![0; count])?;
            Ok(bytes)
        })
        .ok_or(AssistantError::CredentialStore)?;
        match payload.as_slice() {
            [0] => Ok(None),
            [1, ..] => {
                payload.remove(0);
                parse(payload).map(Some)
            }
            _ => Err(AssistantError::CredentialStore),
        }
    }

    pub(super) fn save(key: AssistantKey) -> Result<(), AssistantError> {
        call(|env, class| {
            let bytes = env.byte_array_from_slice(key.expose().as_bytes())?;
            env.call_static_method(class, "save", "([B)V", &[JValue::Object(&bytes)])?
                .v()
        })
        .ok_or(AssistantError::CredentialStore)
    }

    pub(super) fn remove() -> Result<(), AssistantError> {
        call(|env, class| env.call_static_method(class, "forget", "()V", &[])?.v())
            .ok_or(AssistantError::CredentialStore)
    }
}

#[cfg(any(
    feature = "test-support",
    not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        windows
    ))
))]
mod platform {
    use super::{AssistantError, AssistantKey};

    pub(super) fn load() -> Result<Option<AssistantKey>, AssistantError> {
        Ok(None)
    }

    pub(super) fn save(_key: AssistantKey) -> Result<(), AssistantError> {
        Err(AssistantError::CredentialStore)
    }

    pub(super) fn remove() -> Result<(), AssistantError> {
        Err(AssistantError::CredentialStore)
    }
}
