use super::{Browser, DriverError};
use anyhow::Result;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::time::{sleep, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DriverTimeouts {
    pub script: u64,
    pub page_load: u64,
    pub implicit: u64,
}

impl Default for DriverTimeouts {
    fn default() -> Self {
        Self {
            script: 30_000,
            page_load: 60_000,
            implicit: 0,
        }
    }
}

impl DriverTimeouts {
    pub fn updated(mut self, data: &Value) -> Result<Self> {
        let options = data.as_object().ok_or_else(|| {
            DriverError::new("invalid argument", "Тайм-ауты должны быть объектом")
        })?;
        for (key, value) in options {
            let field = match key.as_str() {
                "pageLoad" => &mut self.page_load,
                "script" => &mut self.script,
                "implicit" => &mut self.implicit,
                _ => continue,
            };
            *field = value
                .as_u64()
                .filter(|v| *v <= 9_007_199_254_740_991)
                .ok_or_else(|| {
                    DriverError::new(
                        "invalid argument",
                        "Укажите целое неотрицательное время ожидания в миллисекундах",
                    )
                })?;
        }
        Ok(self)
    }

    pub fn as_json(self) -> Value {
        json!({"script":self.script,"pageLoad":self.page_load,"implicit":self.implicit})
    }
}

impl Browser {
    pub(crate) fn configure_driver(
        &self,
        value: DriverTimeouts,
        strategy: super::PageLoadStrategy,
        strict_file: bool,
    ) {
        self.driver_uploads.lock().unwrap().strict = strict_file;
        self.cdp.input_navigation.configure(strategy);
        *self.driver_timeouts.lock().unwrap() = value;
    }

    pub(super) async fn find_with_wait(
        &self,
        session: &str,
        args: Value,
        wait: u64,
    ) -> Result<Value> {
        let start = Instant::now();
        let limit = Duration::from_millis(wait);
        loop {
            let result = self.dom_command(session, "find", args.clone()).await;
            let missing = match &result {
                Ok(value) => value.as_array().is_some_and(Vec::is_empty),
                Err(error) => error
                    .downcast_ref::<DriverError>()
                    .is_some_and(|e| e.code == "no such element"),
            };
            let remaining = limit.saturating_sub(start.elapsed());
            if !missing || remaining.is_zero() {
                return result;
            }
            sleep(remaining.min(Duration::from_millis(50))).await;
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/webdriver_timeouts.rs"]
mod tests;
