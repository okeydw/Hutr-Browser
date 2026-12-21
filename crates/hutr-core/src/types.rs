use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{
    pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, num::NonZeroU32};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetBrowser {
    #[default]
    Chrome,
    Edge,
    Safari,
    Firefox,
}

impl TargetBrowser {
    pub const ALL: [Self; 4] = [Self::Chrome, Self::Edge, Self::Safari, Self::Firefox];

    pub fn label(self) -> &'static str {
        match self {
            Self::Chrome => "Chrome",
            Self::Edge => "Edge",
            Self::Safari => "Safari",
            Self::Firefox => "Firefox",
        }
    }

    pub fn is_chromium(self) -> bool {
        matches!(self, Self::Chrome | Self::Edge)
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    #[serde(skip)]
    pub id: Uuid,
    pub title: String,
    pub url: String,
    #[serde(skip)]
    pub targets: BTreeSet<Uuid>,
    #[serde(skip)]
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileLock {
    pub salt: String,
    pub hash: String,
    pub iterations: u32,
}

impl ProfileLock {
    const ITERATIONS: u32 = 100_000;

    pub fn from_password(password: &str) -> Result<Self, crate::CoreError> {
        if password.chars().count() < 4 {
            return Err(crate::CoreError::Validation(
                "Пароль профиля должен содержать минимум 4 символа".into(),
            ));
        }
        let mut salt = [0u8; 16];
        SystemRandom::new()
            .fill(&mut salt)
            .map_err(|_| crate::CoreError::Validation("Генератор случайных чисел недоступен".into()))?;
        let mut hash = [0u8; 32];
        pbkdf2::derive(
            pbkdf2::PBKDF2_HMAC_SHA256,
            NonZeroU32::new(Self::ITERATIONS).unwrap(),
            &salt,
            password.as_bytes(),
            &mut hash,
        );
        Ok(Self {
            salt: STANDARD.encode(salt),
            hash: STANDARD.encode(hash),
            iterations: Self::ITERATIONS,
        })
    }

    pub fn verify(&self, password: &str) -> bool {
        let Ok(salt) = STANDARD.decode(&self.salt) else {
            return false;
        };
        let Ok(hash) = STANDARD.decode(&self.hash) else {
            return false;
        };
        let Some(iterations) = NonZeroU32::new(self.iterations) else {
            return false;
        };
        pbkdf2::verify(
            pbkdf2::PBKDF2_HMAC_SHA256,
            iterations,
            &salt,
            password.as_bytes(),
            &hash,
        )
        .is_ok()
    }
}
