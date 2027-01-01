mod client;
pub mod gh;
mod r#match;
mod store;
pub mod sync;
pub mod types;

use crate::shell_env::SharedEnv;

pub use gh::Gh;
pub use r#match::RepoSlug;
pub use store::PrRow;
pub(crate) use store::all as pull_requests_in;
pub use sync::{PrSyncScheduler, start};

/// GitHub's transport, made once: the `gh` CLI, with the user's own login.
#[derive(Clone)]
pub struct Github {
    pub gh: Gh,
}

impl Github {
    pub fn new(env: SharedEnv) -> Self {
        Self { gh: Gh::new(env) }
    }
}
