macro_rules! bail {
    ($code:expr $(,)?) => {
        return Err($crate::Error::from_code($code))
    };
}
macro_rules! ensure {
    ($condition:expr, $code:expr $(,)?) => {
        if !$condition {
            bail!($code);
        }
    };
}
