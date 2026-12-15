mod admission;
mod door;
mod folder;
mod relay;
mod sessions;
mod token;
mod tools;
mod wire;

pub use admission::Admitted;
pub use door::{Door, OpenDoorError};
pub use folder::{PrivateFolder, PrivateSocket};
pub use relay::{Relay, RelayError};

const SOCKET_VARIABLE: &str = "PLUMAGE_RELAY_SOCKET";
const TOKEN_VARIABLE: &str = "PLUMAGE_RELAY_TOKEN";
