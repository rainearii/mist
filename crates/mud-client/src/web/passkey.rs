use crate::{passkey_site::Site, Result};

pub(crate) async fn connect(_: &Site, _: Option<&std::path::Path>) -> Result<tokio::io::DuplexStream> {
    Err("Passkey login is not available in the browser version yet".into())
}
