mod content_kind;
mod show;
mod signin;
mod state_age;

pub use content_kind::{AllowContentKind, BlockContentKind, ContentKindList};
pub use show::show;
pub use signin::{SIGNIN_HELP, signin, signout};
pub use state_age::StateAge;

/// What `unfinished` after an account's change tells the person to look at.
const FIND_OUT: &str = "`ironlark-cli account show` says what the account holds now";
