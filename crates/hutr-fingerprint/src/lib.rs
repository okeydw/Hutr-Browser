pub mod chromium_prefs;
pub mod error;
pub mod extensions;
pub mod headers_rules;
pub mod js_generator;
pub mod privacy;

pub use error::FingerprintError;
pub use headers_rules::generate_header_rules;
pub use js_generator::{generate_fingerprint_script, generate_fingerprint_script_with_version};
