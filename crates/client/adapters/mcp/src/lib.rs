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

use plumage_client_app::RELAY_SOCKET_VARIABLE as SOCKET_VARIABLE;
const TOKEN_VARIABLE: &str = "PLUMAGE_RELAY_TOKEN";
