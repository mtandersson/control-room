//! Optional operator-supplied Protomaps v4 vector archive and browser-only online context capability. Never serves request-derived paths or proxies remote map requests.
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::State,
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use futures_util::stream;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

pub const ARCHIVE_URL: &str = "/assets/basemap.pmtiles";
const HEADER_BYTES: usize = 127;
const ROOT_LIMIT: u64 = 16_384;
const CHUNK_BYTES: usize = 64 * 1024;

#[derive(Clone, Default)]
pub struct Basemap {
    archive: Option<Arc<Archive>>,
    online_available: bool,
}

struct Archive {
    path: PathBuf,
    len: u64,
    modified: SystemTime,
    etag: HeaderValue,
    #[cfg(unix)]
    identity: (u64, u64),
}

/// Which background maps the page can offer. Without any it draws the zones
/// only.
#[derive(Serialize)]
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[cfg_attr(test, schema(as = BasemapAvailability))]
struct Availability {
    /// The server has a local map archive that can be read.
    available: bool,
    /// Where the archive is. Null when `available` is false.
    #[cfg_attr(test, schema(required = true))]
    url: Option<&'static str>,
    /// The owner has allowed the page to offer an online map. Omitted when not.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    online_available: bool,
}

impl Basemap {
    pub fn unavailable() -> Self {
        Self::default()
    }

    /// The caller explicitly chooses the archive. A broken or unreadable archive
    /// degrades to zone geometry; the path/error details are never sent to clients.
    pub fn from_environment() -> Self {
        let local = match std::env::var_os("CONTROL_ROOM_BASEMAP") {
            None => Self::unavailable(),
            Some(path) => match Self::open(path) {
                Ok(archive) => archive,
                Err(_) => {
                    eprintln!(
                        "Optional local basemap unavailable; using approximate bidding zones."
                    );
                    Self::unavailable()
                }
            },
        };
        // Explicit operator opt-in only advertises a capability. The browser
        // must separately choose the online map before sending any request.
        local.with_online_context(
            std::env::var_os("CONTROL_ROOM_ENABLE_OPENFREEMAP").is_some_and(|v| v == "1"),
        )
    }

    pub fn with_online_context(mut self, enabled: bool) -> Self {
        self.online_available = enabled;
        self
    }

    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = fs::canonicalize(path)?;
        let meta = fs::metadata(&path)?;
        if !meta.is_file() || meta.len() < HEADER_BYTES as u64 {
            return Err(invalid_archive());
        }
        let mut file = File::open(&path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(invalid_archive());
        }
        let len = meta.len();
        let modified = meta.modified()?;
        let mut header = [0; HEADER_BYTES];
        file.read_exact(&mut header)?;
        validate_header(&header, len)?;
        // Strong ETag prevents a client combining partial responses from different
        // versions. Read the local file incrementally; never allocate its full size.
        file.seek(SeekFrom::Start(0))?;
        let mut digest = Sha256::new();
        let mut buffer = vec![0; CHUNK_BYTES];
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            digest.update(&buffer[..read]);
        }
        let after = file.metadata()?;
        if after.len() != len || after.modified()? != modified {
            return Err(invalid_archive());
        }
        let hex: String = digest
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let etag = HeaderValue::from_str(&format!("\"{hex}\"")).map_err(|_| invalid_archive())?;
        Ok(Self {
            archive: Some(Arc::new(Archive {
                path,
                len,
                modified,
                etag,
                #[cfg(unix)]
                identity: file_identity(&meta),
            })),
            online_available: false,
        })
    }
}

fn invalid_archive() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid vector PMTiles archive")
}

fn validate_header(header: &[u8; HEADER_BYTES], len: u64) -> io::Result<()> {
    let read = |offset: usize| {
        let mut bytes = [0; 8];
        bytes.copy_from_slice(&header[offset..offset + 8]);
        u64::from_le_bytes(bytes)
    };
    if &header[..7] != b"PMTiles"
        || header[7] != 3
        || header[99] != 1
        || header[100] > header[101]
        || header[101] > 30
        || !(1..=2).contains(&header[97])
        || !(1..=2).contains(&header[98])
    {
        return Err(invalid_archive());
    }
    // Protomaps vector tiles use uncompressed or gzip directories/tiles. Reject
    // truncated sections, overflow, or a root directory outside the initial fetch.
    let mut sections = Vec::new();
    for (offset, length) in [(8, 16), (24, 32), (40, 48), (56, 64)] {
        let start = read(offset);
        let count = read(length);
        if count == 0 {
            if offset != 40 {
                return Err(invalid_archive());
            }
            continue;
        }
        let end = start.checked_add(count).ok_or_else(invalid_archive)?;
        if start < HEADER_BYTES as u64
            || end > len
            || (offset == 8 && end > ROOT_LIMIT)
            || (offset == 24 && count > 4 * 1024 * 1024)
        {
            return Err(invalid_archive());
        }
        sections.push((start, end));
    }
    sections.sort_unstable();
    if sections.windows(2).any(|pair| pair[0].1 > pair[1].0) {
        return Err(invalid_archive());
    }
    Ok(())
}

#[cfg(unix)]
fn file_identity(meta: &Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

impl Archive {
    fn current(&self, meta: &Metadata) -> bool {
        let same_identity = {
            #[cfg(unix)]
            {
                self.identity == file_identity(meta)
            }
            #[cfg(not(unix))]
            {
                true
            }
        };
        same_identity
            && meta.is_file()
            && meta.len() == self.len
            && meta.modified().ok() == Some(self.modified)
    }

    async fn file(&self) -> io::Result<tokio::fs::File> {
        // Reopen for each request so concurrent range reads have independent file positions.
        // Operators must keep the archive read-only while the process runs.
        let meta = tokio::fs::metadata(&self.path).await?;
        if !self.current(&meta) {
            return Err(invalid_archive());
        }
        let file = tokio::fs::File::open(&self.path).await?;
        if !self.current(&file.metadata().await?) {
            return Err(invalid_archive());
        }
        Ok(file)
    }
}

pub fn router(archive: Basemap) -> Router {
    Router::new()
        .route("/api/v1/basemap", get(availability))
        .route(ARCHIVE_URL, get(serve_archive))
        .with_state(archive)
}

/// Tell which background maps there are
///
/// The map works without any. This contacts nobody: an online map is only
/// fetched by the page, once the user has chosen it.
#[cfg_attr(test, utoipa::path(
    get,
    path = "/api/v1/basemap",
    operation_id = "getBasemap",
    responses(
        (status = 200, description = "Basemap availability", body = Availability, headers(("Cache-Control" = String, description = "no-store"))),
    )
))]
async fn availability(State(basemap): State<Basemap>) -> impl IntoResponse {
    let available = if let Some(archive) = &basemap.archive {
        archive.file().await.is_ok()
    } else {
        false
    };
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(Availability {
            available,
            url: available.then_some(ARCHIVE_URL),
            online_available: basemap.online_available,
        }),
    )
}

/// Returns a single inclusive byte range. Multi-range and malformed requests are
/// deliberately unsupported; callers receive a 416 with the full file length.
fn parse_range(value: &str, len: u64) -> Option<(u64, u64)> {
    let value = value.strip_prefix("bytes=")?;
    let (left, right) = value.split_once('-')?;
    let number = |part: &str| {
        (!part.is_empty() && part.bytes().all(|c| c.is_ascii_digit()))
            .then(|| part.parse::<u64>().ok())
            .flatten()
    };
    if left.is_empty() {
        let suffix = number(right)?;
        return (suffix > 0 && len > 0).then(|| (len.saturating_sub(suffix), len - 1));
    }
    let start = number(left)?;
    let last = if right.is_empty() {
        len.checked_sub(1)?
    } else {
        number(right)?.min(len.checked_sub(1)?)
    };
    (start <= last && start < len).then_some((start, last))
}

fn etag_matches(value: &HeaderValue, etag: &HeaderValue, weak: bool) -> bool {
    let Ok(value) = value.to_str() else {
        return false;
    };
    let Ok(etag) = etag.to_str() else {
        return false;
    };
    value.split(',').map(str::trim).any(|tag| {
        tag == "*"
            || (if weak {
                tag.strip_prefix("W/").unwrap_or(tag)
            } else {
                tag
            }) == etag
    })
}

fn response(
    archive: &Archive,
    status: StatusCode,
    length: Option<u64>,
    range: Option<String>,
    body: Body,
) -> Response {
    let mut builder = Response::builder()
        .status(status)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, archive.etag.clone())
        .header(
            header::CACHE_CONTROL,
            "public, max-age=300, must-revalidate",
        )
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if let Some(length) = length {
        builder = builder.header(header::CONTENT_LENGTH, length);
    }
    if let Some(range) = range {
        builder = builder.header(header::CONTENT_RANGE, range);
    }
    builder
        .body(body)
        .expect("valid static archive response headers")
}

async fn serve_archive(
    State(basemap): State<Basemap>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    let Some(archive) = &basemap.archive else {
        return (StatusCode::NOT_FOUND, [(header::CACHE_CONTROL, "no-store")]).into_response();
    };
    let Ok(mut file) = archive.file().await else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::CACHE_CONTROL, "no-store")],
        )
            .into_response();
    };
    if headers
        .get(header::IF_MATCH)
        .is_some_and(|tag| !etag_matches(tag, &archive.etag, false))
    {
        return response(
            archive,
            StatusCode::PRECONDITION_FAILED,
            Some(0),
            None,
            Body::empty(),
        );
    }
    if headers
        .get(header::IF_NONE_MATCH)
        .is_some_and(|tag| etag_matches(tag, &archive.etag, true))
    {
        return response(archive, StatusCode::NOT_MODIFIED, None, None, Body::empty());
    }
    // HEAD is metadata only. If-Range mismatch ignores the range, as required by HTTP.
    let range = if method == Method::HEAD
        || headers
            .get(header::IF_RANGE)
            .is_some_and(|tag| tag != archive.etag)
    {
        None
    } else {
        headers.get(header::RANGE)
    };
    let (status, start, end) = if let Some(range) = range {
        if headers.get_all(header::RANGE).iter().count() != 1 {
            return response(
                archive,
                StatusCode::RANGE_NOT_SATISFIABLE,
                Some(0),
                Some(format!("bytes */{}", archive.len)),
                Body::empty(),
            );
        }
        let Some((start, end)) = range
            .to_str()
            .ok()
            .and_then(|value| parse_range(value, archive.len))
        else {
            return response(
                archive,
                StatusCode::RANGE_NOT_SATISFIABLE,
                Some(0),
                Some(format!("bytes */{}", archive.len)),
                Body::empty(),
            );
        };
        (StatusCode::PARTIAL_CONTENT, start, end)
    } else {
        (StatusCode::OK, 0, archive.len - 1)
    };
    let length = end - start + 1;
    let content_range = (status == StatusCode::PARTIAL_CONTENT)
        .then(|| format!("bytes {start}-{end}/{}", archive.len));
    if method == Method::HEAD {
        return response(archive, status, Some(length), content_range, Body::empty());
    }
    if file.seek(SeekFrom::Start(start)).await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    // Stream at most 64 KiB per read. Large archives and concurrent clients do
    // not require loading an entire archive or requested range into memory.
    let stream = stream::try_unfold((file, length), |(mut file, remaining)| async move {
        if remaining == 0 {
            return Ok::<_, io::Error>(None);
        }
        let mut buffer = vec![0; remaining.min(CHUNK_BYTES as u64) as usize];
        file.read_exact(&mut buffer).await?;
        let count = buffer.len() as u64;
        Ok(Some((Bytes::from(buffer), (file, remaining - count))))
    });
    response(
        archive,
        status,
        Some(length),
        content_range,
        Body::from_stream(stream),
    )
}

#[cfg(test)]
pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    #[derive(utoipa::OpenApi)]
    #[openapi(paths(availability))]
    struct Api;
    <Api as utoipa::OpenApi>::openapi()
}
