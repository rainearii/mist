use crate::Result;

pub(crate) async fn connect() -> Result<tokio::io::DuplexStream> {
    Err("Passkey login is not available in the browser version yet".into())
}
