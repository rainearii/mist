//! Authenticated package operations. Only packages that Explore lists can be
//! downloaded. An uploaded filename never grants access to a local path.
use super::*;
use crate::package_manager::Request as Action;
#[cfg(target_os = "emscripten")]
use crate::web::reqwest;

pub(crate) type Reply = tokio::sync::oneshot::Sender<Result<serde_json::Value, String>>;

#[derive(Deserialize)]
pub(super) struct Upload {
    generation: u64,
    filename: String,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Operation {
    Discard {
        generation: u64,
        revision: String,
    },
    List {
        generation: u64,
    },
    Catalogue {
        generation: u64,
        file: String,
    },
    Install {
        generation: u64,
        revision: String,
        sha256: String,
    },
    Remove {
        generation: u64,
        revision: String,
        name: String,
    },
    Restore {
        generation: u64,
        revision: String,
        name: String,
    },
    Choices {
        generation: u64,
    },
    Choose {
        generation: u64,
        game: String,
        name: String,
        choice: crate::offers::Choice,
    },
    OfferProxy {
        generation: u64,
        allow: bool,
    },
    Backups {
        generation: u64,
    },
    RestoreList {
        generation: u64,
        revision: String,
        name: String,
    },
}

/// The packages that were tested with M*st.
#[derive(Deserialize)]
pub(super) struct Catalogue {
    revision: String,
    pub(super) items: Vec<Item>,
    /// These versions do not start by themselves, so Explore leaves them out.
    #[serde(skip)]
    pub(super) unusable: Vec<Item>,
}

#[derive(Deserialize)]
pub(super) struct Item {
    pub(super) file: String,
    pub(super) version: String,
    pub(super) sha256: String,
    required: Vec<String>,
    url: Option<String>,
}

pub(super) fn pinned() -> &'static Catalogue {
    static DATA: std::sync::OnceLock<Catalogue> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        let mut catalogue: Catalogue =
            serde_json::from_str(include_str!("../../../../tools/catalogue.json")).expect("invalid bundled catalogue");
        catalogue.items.retain(|item| item.url.is_none());
        (catalogue.items, catalogue.unusable) = std::mem::take(&mut catalogue.items)
            .into_iter()
            .partition(|item| item.required.iter().any(|s| s == "package"));
        catalogue
    })
}

#[derive(Deserialize)]
pub(super) struct Check {
    #[serde(default)]
    check: bool,
}

pub(super) async fn catalogue(State(console): State<Arc<Console>>, Query(query): Query<Check>) -> Response {
    Json(console.explore(query.check).await).into_response()
}

impl Console {
    async fn explore(&self, check: bool) -> Vec<explore::Entry> {
        // Games that the connection manager started share one list, as they do the theme.
        let shared = self.theme.path.as_deref().and_then(std::path::Path::parent);
        let path = shared.unwrap_or(&self.font_home).join("explore-packages.json");
        explore::list(&self.explore, &path, check).await
    }
}

async fn download(file: String, listed: &[explore::Entry]) -> Result<Action, String> {
    let item = listed
        .iter()
        .find(|item| item.file == file)
        .ok_or("Unknown catalogue entry.")?;
    // What was not tested comes as it is today.
    let revision = item.sha256.map_or("main", |_| &pinned().revision);
    let mut url = reqwest::Url::parse("https://raw.githubusercontent.com/Mudlet/mudlet-package-repository/").unwrap();
    url.path_segments_mut()
        .unwrap()
        .pop_if_empty()
        .extend([revision, "packages", &item.file]);
    let bytes = crate::fetch::package(url)
        .await
        .map_err(|e| format!("Package download failed. {e}"))?;
    if item
        .sha256
        .is_some_and(|sha256| crate::assets::digest(&bytes) != sha256)
    {
        return Err("Downloaded file did not match the catalogue checksum.".into());
    }
    Ok(Action::Review { filename: file, bytes })
}

async fn dispatch(console: &Console, generation: u64, request: Action) -> Response {
    let (reply, result) = tokio::sync::oneshot::channel();
    if console
        .input
        .try_send(Command::Packages {
            generation,
            request,
            reply,
        })
        .is_err()
    {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    match tokio::time::timeout(std::time::Duration::from_secs(300), result).await {
        Ok(Ok(Ok(view))) => Json(view).into_response(),
        Ok(Ok(Err(reason))) => (StatusCode::CONFLICT, reason).into_response(),
        _ => (
            StatusCode::REQUEST_TIMEOUT,
            "Reopen the manager to check installed packages.",
        )
            .into_response(),
    }
}

pub(super) async fn operation(State(console): State<Arc<Console>>, Json(op): Json<Operation>) -> Response {
    let (generation, request) = match op {
        Operation::Discard { generation, revision } => (generation, Action::Discard { revision }),
        Operation::List { generation } => (generation, Action::List),
        Operation::Backups { generation } => (generation, Action::Backups),
        Operation::RestoreList {
            generation,
            revision,
            name,
        } => (generation, Action::RestoreList { revision, name }),
        Operation::Install {
            generation,
            revision,
            sha256,
        } => (generation, Action::Install { revision, sha256 }),
        Operation::Remove {
            generation,
            revision,
            name,
        } => (generation, Action::Remove { revision, name }),
        Operation::Restore {
            generation,
            revision,
            name,
        } => (generation, Action::Restore { revision, name }),
        Operation::Choices { generation } => (generation, Action::Choices),
        Operation::Choose {
            generation,
            game,
            name,
            choice,
        } => (generation, Action::Choose { game, name, choice }),
        Operation::OfferProxy { generation, allow } => (generation, Action::OfferProxy { allow }),
        Operation::Catalogue { generation, file } => match download(file, &console.explore(false).await).await {
            Ok(request) => (generation, request),
            Err(error) => return (StatusCode::CONFLICT, error).into_response(),
        },
    };
    dispatch(&console, generation, request).await
}

// WebView sends a File with a known size. Never trust Content-Length as
// the only bound, including for requests without a length header.
async fn stage(filename: String, size: u64, body: axum::body::Body) -> io::Result<Action> {
    use futures_util::StreamExt;
    use sha2::{Digest, Sha256};
    #[cfg(target_os = "emscripten")]
    use std::io::{Seek, Write};
    #[cfg(not(target_os = "emscripten"))]
    use tokio::io::{AsyncSeekExt, AsyncWriteExt, BufWriter};

    // Let the OS reclaim the upload even after a hard process exit.
    let file = tempfile::tempfile()?;
    #[cfg(target_os = "emscripten")]
    let mut writer = file.try_clone()?;
    #[cfg(not(target_os = "emscripten"))]
    let mut writer = BufWriter::with_capacity(256 * 1024, tokio::fs::File::from_std(file.try_clone()?));
    let mut chunks = body.into_data_stream();
    let mut remaining = size;
    let mut hash = Sha256::new();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(io::Error::other)?;
        remaining = remaining
            .checked_sub(chunk.len() as u64)
            .ok_or(io::ErrorKind::InvalidData)?;
        #[cfg(target_os = "emscripten")]
        writer.write_all(&chunk)?;
        #[cfg(not(target_os = "emscripten"))]
        writer.write_all(&chunk).await?;
        hash.update(&chunk);
    }
    if remaining != 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    #[cfg(target_os = "emscripten")]
    writer.rewind()?;
    #[cfg(not(target_os = "emscripten"))]
    {
        writer.flush().await?;
        writer.rewind().await?;
    }
    let sha256 = crate::assets::digest_hex(hash.finalize());
    Ok(Action::Large { filename, file, sha256 })
}

pub(super) async fn upload(
    State(console): State<Arc<Console>>,
    Query(query): Query<Upload>,
    request: Request,
) -> Response {
    let size = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
        .unwrap_or_default();
    // Bound both body readers while the package operation permit is held.
    let deadline = std::time::Duration::from_secs(300);
    #[cfg(test)]
    let deadline = request
        .extensions()
        .get::<super::tests::UploadTimeout>()
        .map_or(deadline, |t| t.0);
    let filename = query.filename;
    let body = request.into_body();
    let request = if size <= mud_package::MAX_ARCHIVE {
        let read = axum::body::to_bytes(body, mud_package::MAX_ARCHIVE as usize);
        let Ok(result) = tokio::time::timeout(deadline, read).await else {
            return StatusCode::REQUEST_TIMEOUT.into_response();
        };
        let Ok(bytes) = result else {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                "Large files must include a content length.",
            )
                .into_response();
        };
        Action::Review {
            filename,
            bytes: bytes.to_vec(),
        }
    } else {
        if size > mud_package::MAX_LOCAL_ARCHIVE
            || !filename
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("zip") || ext.eq_ignore_ascii_case("mpackage"))
        {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                format!(
                    "Choose a .zip or .mpackage up to {} MiB.",
                    mud_package::MAX_LOCAL_ARCHIVE >> 20
                ),
            )
                .into_response();
        }
        match tokio::time::timeout(deadline, stage(filename, size, body)).await {
            Ok(Ok(action)) => action,
            Ok(Err(_)) => {
                return (
                    StatusCode::BAD_REQUEST,
                    "Could not stage the package. Check temporary disk space and retry.",
                )
                    .into_response()
            }
            Err(_) => return StatusCode::REQUEST_TIMEOUT.into_response(),
        }
    };
    dispatch(&console, query.generation, request).await
}

#[derive(Deserialize)]
pub(super) struct Export {
    generation: u64,
}

pub(super) async fn export(
    State(console): State<Arc<Console>>,
    Query(query): Query<Export>,
    request: Request,
) -> Response {
    let limit = mud_package::MAX_ARCHIVE as usize + crate::package_export::MAX_SPEC;
    let read = axum::body::to_bytes(request.into_body(), limit);
    let Ok(result) = tokio::time::timeout(std::time::Duration::from_secs(300), read).await else {
        return StatusCode::REQUEST_TIMEOUT.into_response();
    };
    let Ok(body) = result else {
        return (StatusCode::PAYLOAD_TOO_LARGE, "Choose at most 48 MiB of files.").into_response();
    };
    // The error type cannot be held across an await.
    let request = crate::package_export::Request::read(&body).map_err(|error| error.to_string());
    match request {
        Ok(request) => dispatch(&console, query.generation, Action::Export(Box::new(request))).await,
        Err(error) => (StatusCode::CONFLICT, error).into_response(),
    }
}

// Acquire before buffering or staging a request body.
pub(super) async fn limit(State(console): State<Arc<Console>>, req: Request, next: Next) -> Response {
    let Ok(_permit) = console.package_slot.try_acquire() else {
        return (StatusCode::CONFLICT, "A package operation is already in progress.").into_response();
    };
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn large_upload_checks_length_hash_and_rewinds() {
        use axum::body::Body;
        use std::io::Read;
        for size in [3, 5] {
            assert!(stage("test.zip".into(), size, Body::from("test")).await.is_err());
        }
        let Action::Large { mut file, sha256, .. } = stage("test.zip".into(), 4, Body::from("test")).await.unwrap()
        else {
            panic!("expected a staged file")
        };
        assert_eq!(sha256, crate::assets::digest(b"test"));
        let mut data = String::new();
        file.read_to_string(&mut data).unwrap();
        assert_eq!(data, "test");
    }

    #[test]
    fn catalogue_only_offers_verified_package_inputs() {
        let data = pinned();
        assert!(!data.items.is_empty());
        assert_eq!(data.revision.len(), 40);
        for item in &data.items {
            assert!(item.url.is_none() && item.required.iter().any(|r| r == "package"));
            assert!(!item.file.contains(['/', '\\']));
            assert_eq!(item.sha256.len(), 64);
        }
    }

    #[tokio::test]
    async fn arbitrary_addresses_cannot_be_downloaded() {
        assert!(download(
            "https://example.org/package".into(),
            &explore::Saved::default().entries()
        )
        .await
        .is_err());
    }
}
