//! Console fonts stay in the profile. Only the built-in manifest selects
//! network resources, archive members and storage paths.
use super::*;
#[cfg(target_os = "emscripten")]
use crate::web::reqwest;
use crate::{assets::digest, storage::Storage};
use std::{
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

#[derive(Deserialize, serde::Serialize)]
struct File {
    file: String,
    size: usize,
    #[serde(skip_serializing)]
    url: String,
    #[serde(skip_serializing)]
    hash: String,
}
#[derive(Deserialize, serde::Serialize)]
struct Pack {
    id: String,
    name: String,
    files: Vec<File>,
}
fn packs() -> &'static [Pack] {
    static ALL: OnceLock<Vec<Pack>> = OnceLock::new();
    ALL.get_or_init(|| serde_json::from_str(include_str!("../../fonts/packs.json")).expect("font manifest"))
}
type Failure = (StatusCode, &'static str);
const INVALID: Failure = (StatusCode::CONFLICT, "Font verification failed. No changes were made.");
const DOWNLOAD: Failure = (
    StatusCode::BAD_GATEWAY,
    "Font download failed. Check your connection and try again.",
);
const DISK: Failure = (
    StatusCode::CONFLICT,
    "Cannot access the profile font archive. Check permissions and try again.",
);
impl Pack {
    fn path(&self, home: &Path) -> PathBuf {
        home.join(format!("mist-font-{}.zip", self.id))
    }
    // Return only verified members in manifest order. Never extract archive paths.
    fn verify(&self, archive: &[u8]) -> Result<Vec<u8>, Failure> {
        let mut zip = ZipArchive::new(Cursor::new(archive)).map_err(|_| INVALID)?;
        if zip.len() != self.files.len() {
            return Err(INVALID);
        }
        let mut out = Vec::new();
        for item in &self.files {
            let start = out.len();
            let file = zip.by_name(&item.file).map_err(|_| INVALID)?;
            file.take(item.size as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|_| INVALID)?;
            if out.len() - start != item.size || digest(&out[start..]) != item.hash {
                return Err(INVALID);
            }
        }
        Ok(out)
    }
    async fn download(&self) -> Result<Vec<u8>, Failure> {
        if self.id == "hack" {
            return Ok(include_bytes!("../../fonts/Hack.zip").to_vec());
        }
        let client = crate::fetch::builder()
            .timeout(Duration::from_secs(25))
            .build()
            .map_err(|_| DOWNLOAD)?;
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for item in &self.files {
            if !item.url.starts_with("https://raw.githubusercontent.com/google/fonts/") {
                return Err(INVALID);
            }
            let mut response = client.get(&item.url).send().await.map_err(|_| DOWNLOAD)?;
            if response.status() != StatusCode::OK {
                return Err(DOWNLOAD);
            }
            let mut remaining = item.size;
            zip.start_file(
                item.file.as_str(),
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )
            .map_err(|_| INVALID)?;
            while let Some(chunk) = response.chunk().await.map_err(|_| DOWNLOAD)? {
                remaining = remaining.checked_sub(chunk.len()).ok_or(INVALID)?;
                zip.write_all(&chunk).map_err(|_| INVALID)?;
            }
            if remaining != 0 {
                return Err(INVALID);
            }
        }
        Ok(zip.finish().map_err(|_| INVALID)?.into_inner())
    }
}
#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Action {
    Load,
    Install,
    Remove,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RequestBody {
    name: String,
    action: Action,
}
pub(super) async fn list(State(console): State<Arc<Console>>) -> Json<serde_json::Value> {
    let installed: Vec<_> = packs()
        .iter()
        .filter(|p| p.path(&console.font_home).symlink_metadata().is_ok_and(|m| m.is_file()))
        .map(|p| &p.name)
        .collect();
    Json(serde_json::json!({"packs":packs(),"installed":installed}))
}
pub(super) async fn handle(
    State(console): State<Arc<Console>>,
    Json(request): Json<RequestBody>,
) -> Result<Response, Failure> {
    let pack = packs()
        .iter()
        .find(|p| p.name == request.name)
        .ok_or((StatusCode::NOT_FOUND, "Unknown font."))?;
    let _permit = console
        .font_slot
        .try_acquire()
        .map_err(|_| (StatusCode::TOO_MANY_REQUESTS, "Another font operation is in progress."))?;
    let mut storage = Storage::open(&pack.path(&console.font_home)).map_err(|_| DISK)?;
    let bytes = if let Some(existing) = storage.contents() {
        let verified = pack.verify(existing)?;
        if request.action == Action::Remove {
            storage.remove().map_err(|_| DISK)?;
            return Ok(StatusCode::NO_CONTENT.into_response());
        }
        verified
    } else if request.action == Action::Install {
        let archive = pack.download().await?;
        let verified = pack.verify(&archive)?;
        storage.save(&archive).map_err(|_| DISK)?;
        verified
    } else {
        return Err((
            StatusCode::NOT_FOUND,
            "Font missing from this profile. Install it in Appearance.",
        ));
    };
    Ok(bytes.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changed_member_with_valid_zip_checksum_fails_verification() {
        let hack = packs().iter().find(|p| p.id == "hack").unwrap();
        let bytes = hack.verify(include_bytes!("../../fonts/Hack.zip")).unwrap();
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        let mut offset = 0;
        for file in &hack.files {
            archive
                .start_file(
                    file.file.as_str(),
                    SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
                )
                .unwrap();
            let mut data = bytes[offset..offset + file.size].to_vec();
            if file.file == "Hack-Regular.ttf" {
                data[100] ^= 1;
            }
            archive.write_all(&data).unwrap();
            offset += file.size;
        }
        assert_eq!(hack.verify(&archive.finish().unwrap().into_inner()), Err(INVALID));
    }

    #[tokio::test]
    async fn portable_fonts_require_auth_and_never_overwrite_unverified_files() {
        let home = tempfile::tempdir().unwrap();
        let (_bridge, url) = bind(Art::new(home.path()), home.path().to_owned(), Default::default())
            .await
            .unwrap();
        let (base, token) = url.split_once('#').unwrap();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let endpoint = format!("{base}font-packs");
        assert_eq!(client.get(&endpoint).send().await.unwrap().status(), 401);
        assert_eq!(client.post(&endpoint).send().await.unwrap().status(), 401);
        let request = |action: &str, name: &str| {
            client
                .post(&endpoint)
                .bearer_auth(token)
                .header(header::CONTENT_TYPE, "application/json")
                .body(serde_json::json!({"name":name,"action":action}).to_string())
                .send()
        };
        assert_eq!(request("install", "../Hack").await.unwrap().status(), 404);
        assert_eq!(request("load", "Hack").await.unwrap().status(), 404);
        let installed = request("install", "Hack").await.unwrap().bytes().await.unwrap();
        assert!(installed.starts_with(b"The work in the Hack project"));
        assert_eq!(request("load", "Hack").await.unwrap().bytes().await.unwrap(), installed);
        assert_eq!(request("remove", "Hack").await.unwrap().status(), 204);
        let path = home.path().join("mist-font-hack.zip");
        assert!(!path.exists());
        std::fs::write(&path, b"other data").unwrap();
        for action in ["load", "install", "remove"] {
            assert_eq!(request(action, "Hack").await.unwrap().status(), 409);
        }
        assert_eq!(std::fs::read(path).unwrap(), b"other data");
    }
}
