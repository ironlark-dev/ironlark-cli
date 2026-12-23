mod handle;
mod label;
mod token;

pub use handle::Handle;
pub use label::Label;
pub use token::Token;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Malformed {
    #[error("'{text}' is not a usable handle: {reason}")]
    Handle { text: String, reason: String },

    #[error("'{text}' is not a usable label: {reason}")]
    Label { text: String, reason: String },

    #[error("this is not an author token: {reason}")]
    Token { reason: String },
}
