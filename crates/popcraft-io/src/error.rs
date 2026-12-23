use std::fmt;

/// Structured errors for 3D import, image codec, and 2D export operations.
#[derive(Debug)]
pub enum IoError {
    Io(std::io::Error),
    UnsupportedFormat(String),
    Parse {
        format: &'static str,
        line: Option<usize>,
        message: String,
    },
}

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::UnsupportedFormat(ext) => write!(f, "unsupported format: '{ext}'"),
            Self::Parse {
                format,
                line: Some(line),
                message,
            } => write!(f, "{format} parse error at line {line}: {message}"),
            Self::Parse {
                format,
                line: None,
                message,
            } => write!(f, "{format} parse error: {message}"),
        }
    }
}

impl std::error::Error for IoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::UnsupportedFormat(_) | Self::Parse { .. } => None,
        }
    }
}

impl From<std::io::Error> for IoError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}
