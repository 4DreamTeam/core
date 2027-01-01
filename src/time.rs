//! Unix timestamps. Work and Project use milliseconds, Knowledge also records microseconds.
use crate::Result;
pub(crate) fn millis() -> Result<i64> {
    Ok(micros()? / 1000)
}
pub(crate) fn micros() -> Result<i64> {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| crate::Error::from_code("invalid_request"))?
            .as_micros(),
    )
    .map_err(|_| crate::Error::from_code("invalid_request"))
}
