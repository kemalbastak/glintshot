use std::error::Error as _;
use std::future::{Future, poll_fn};
use std::path::PathBuf;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Poll;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use glintshot_core::updater::{AfterInstall, CheckFailure, DownloadResult, Offer};
use minisign_verify::Signature;
use tauri::async_runtime::spawn_blocking;
use tauri::{AppHandle, Runtime, Url};
use tauri_plugin_updater::{Error, Update, UpdaterBuilder, UpdaterExt};

use crate::updater::{BoxFuture, UpdaterConfig, decoded_text};
use crate::updater_cache::{MAX_ARCHIVE_BYTES, UpdateCache};

const MAX_VERSION_CHARS: usize = 32;
const MAX_NOTES_CHARS: usize = 2_000;
const UNHASHED_SIGNATURE: &[u8] = b"Ed";

pub type ProgressSink = Arc<dyn Fn(u64, Option<u64>) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallFailure {
    ArchiveMissing,
    Signature,
    Replace,
    InstallerNotStarted,
}

pub struct ExitWork {
    has_run: AtomicBool,
    work: Box<dyn Fn() + Send + Sync>,
}

impl ExitWork {
    pub fn new(work: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            has_run: AtomicBool::new(false),
            work: Box::new(work),
        })
    }

    pub fn run(&self) {
        self.has_run.store(true, Ordering::SeqCst);
        (self.work)();
    }

    pub fn has_run(&self) -> bool {
        self.has_run.load(Ordering::SeqCst)
    }
}

pub trait UpdateTransport: Send + Sync {
    fn check(&self) -> BoxFuture<'_, Result<Option<Offer>, CheckFailure>>;
    fn download(&self, version: &str, progress: ProgressSink) -> BoxFuture<'_, DownloadResult>;
    fn install(&self, then: AfterInstall) -> Result<(), InstallFailure>;
    fn discard(&self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferLimits {
    pub check: Duration,
    pub connect: Duration,
    pub stall: Duration,
    pub download: Duration,
    pub archive_bytes: u64,
}

impl Default for TransferLimits {
    fn default() -> Self {
        Self {
            check: Duration::from_secs(15),
            connect: Duration::from_secs(10),
            stall: Duration::from_secs(60),
            download: Duration::from_secs(30 * 60),
            archive_bytes: MAX_ARCHIVE_BYTES,
        }
    }
}

pub struct Pending {
    update: Update,
    path: PathBuf,
    version: String,
}

#[derive(Default)]
struct Archives {
    last_number: u64,
    receiving: Option<u64>,
    pending: Option<Pending>,
}

type SharedArchives = Arc<Mutex<Archives>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Receiving {
    number: u64,
    archives: SharedArchives,
}

impl Receiving {
    fn begin(archives: &SharedArchives) -> Self {
        let mut held = lock(archives);
        held.last_number += 1;
        held.receiving = Some(held.last_number);
        Self {
            number: held.last_number,
            archives: Arc::clone(archives),
        }
    }
}

impl Drop for Receiving {
    fn drop(&mut self) {
        lock(&self.archives)
            .receiving
            .take_if(|number| *number == self.number);
    }
}

fn keep(
    cache: &UpdateCache,
    archives: &SharedArchives,
    number: u64,
    update: Update,
    bytes: &[u8],
) -> DownloadResult {
    let path = match cache.store(number, bytes) {
        Ok(path) => path,
        Err(error) => {
            tracing::warn!(code = "updater_cache_failed", error = %error);
            return DownloadResult::Failed;
        }
    };
    let mut held = lock(archives);
    let is_wanted = held.receiving.take_if(|wanted| *wanted == number).is_some();
    let (unneeded, result) = if is_wanted {
        let version = update.version.clone();
        let replaced = held.pending.replace(Pending {
            update,
            path,
            version,
        });
        (replaced.map(|old| old.path), DownloadResult::Stored)
    } else {
        (Some(path), DownloadResult::Failed)
    };
    drop(held);
    if let Some(path) = unneeded {
        cache.remove(&path);
    }
    result
}

enum Refusal {
    TooLarge,
    Plugin(Error),
}

fn is_prehashed(signature: &str) -> bool {
    let Some(text) = decoded_text(signature) else {
        return false;
    };
    let algorithm = text
        .lines()
        .nth(1)
        .and_then(|line| STANDARD.decode(line).ok());
    Signature::decode(&text).is_ok()
        && algorithm.is_some_and(|bytes| !bytes.starts_with(UNHASHED_SIGNATURE))
}

fn check_failure(error: &Error) -> CheckFailure {
    match error {
        Error::Reqwest(error) if error.is_connect() || error.is_timeout() => CheckFailure::Offline,
        Error::Reqwest(error)
            if error
                .source()
                .is_some_and(|source| source.is::<serde_json::Error>()) =>
        {
            CheckFailure::Invalid
        }
        Error::Serialization(_)
        | Error::Semver(_)
        | Error::UrlParse(_)
        | Error::InsecureTransportProtocol => CheckFailure::Invalid,
        _ => CheckFailure::Server,
    }
}

fn is_bad_signature(error: &Error) -> bool {
    matches!(
        error,
        Error::Minisign(_)
            | Error::Base64(_)
            | Error::SignatureUtf8(_)
            | Error::SignedVersionMismatch { .. }
            | Error::MissingSignedVersion
    )
}

pub struct PluginTransport<R: Runtime> {
    app: AppHandle<R>,
    config: UpdaterConfig,
    cache: UpdateCache,
    limits: TransferLimits,
    exit_work: Arc<ExitWork>,
    found: Mutex<Option<Update>>,
    archives: SharedArchives,
}

impl<R: Runtime> PluginTransport<R> {
    pub fn new(
        app: AppHandle<R>,
        config: UpdaterConfig,
        cache: UpdateCache,
        limits: TransferLimits,
        exit_work: Arc<ExitWork>,
    ) -> Self {
        Self {
            app,
            config,
            cache,
            limits,
            exit_work,
            found: Mutex::new(None),
            archives: SharedArchives::default(),
        }
    }

    pub fn pending_archive(&self) -> Option<(String, Vec<u8>)> {
        let held = lock(&self.archives);
        let pending = held.pending.as_ref()?;
        let bytes = self.cache.read(&pending.path).ok()?;
        pending.update.verify(&bytes).ok()?;
        Some((pending.version.clone(), bytes))
    }

    fn builder(&self) -> UpdaterBuilder {
        let https_only = self.config.https_only;
        let TransferLimits { connect, stall, .. } = self.limits;
        let exit_work = Arc::clone(&self.exit_work);
        self.app
            .updater_builder()
            .on_before_exit(move || exit_work.run())
            .configure_client(move |client| {
                client
                    .https_only(https_only)
                    .referer(false)
                    .connect_timeout(connect)
                    .read_timeout(stall)
            })
    }

    fn is_own_archive(&self, archive: &Url) -> bool {
        let endpoint = &self.config.endpoint;
        let mut segments = endpoint.path_segments().into_iter().flatten();
        let (Some(owner), Some(repository)) = (segments.next(), segments.next()) else {
            return false;
        };
        archive.origin() == endpoint.origin()
            && archive.username().is_empty()
            && archive.password().is_none()
            && archive
                .path()
                .starts_with(&format!("/{owner}/{repository}/releases/download/"))
    }

    fn is_acceptable(&self, update: &Update) -> bool {
        update.version.chars().count() <= MAX_VERSION_CHARS
            && !update.signature.is_empty()
            && self.is_own_archive(&update.download_url)
    }

    async fn find(&self) -> Result<Option<Update>, CheckFailure> {
        let updater = self.builder().timeout(self.limits.check).build();
        let found = match updater {
            Ok(updater) => updater.check().await,
            Err(error) => Err(error),
        };
        match found {
            Ok(Some(update)) if !self.is_acceptable(&update) => Err(CheckFailure::Invalid),
            Ok(found) => Ok(found),
            Err(Error::TargetNotFound(_) | Error::TargetsNotFound(_)) => Ok(None),
            Err(error) => Err(check_failure(&error)),
        }
    }

    async fn look_for_update(&self) -> Result<Option<Offer>, CheckFailure> {
        let found = self
            .find()
            .await
            .inspect_err(|reason| self.log_failure(*reason))?
            .map(|mut update| {
                update.timeout = Some(self.limits.download);
                update.raw_json = serde_json::Value::Null;
                update.body = update
                    .body
                    .map(|notes| notes.chars().take(MAX_NOTES_CHARS).collect());
                update
            });
        let offer = found.as_ref().map(|update| Offer {
            version: update.version.clone(),
            notes: update.body.clone(),
        });
        *lock(&self.found) = found;
        Ok(offer)
    }

    fn log_failure(&self, reason: CheckFailure) {
        tracing::warn!(
            code = "updater_check_failed",
            kind = ?reason,
            host = self.config.endpoint.host_str()
        );
    }

    async fn fetch(&self, update: &Update, progress: ProgressSink) -> Result<Vec<u8>, Refusal> {
        let limit = self.limits.archive_bytes;
        let is_too_large = AtomicBool::new(false);
        let mut received = 0_u64;
        let on_chunk = |length: usize, total: Option<u64>| {
            received = received.saturating_add(length as u64);
            if received.max(total.unwrap_or(0)) > limit {
                is_too_large.store(true, Ordering::Relaxed);
            } else {
                progress(received, total);
            }
        };
        let mut download = pin!(update.download(on_chunk, || {}));
        poll_fn(|context| {
            let polled = download.as_mut().poll(context);
            if is_too_large.load(Ordering::Relaxed) {
                return Poll::Ready(Err(Refusal::TooLarge));
            }
            polled.map_err(Refusal::Plugin)
        })
        .await
    }

    async fn receive(&self, version: String, progress: ProgressSink) -> DownloadResult {
        let found = lock(&self.found).clone();
        let Some(update) = found.filter(|update| update.version == version) else {
            tracing::warn!(code = "updater_offer_lost");
            return DownloadResult::Failed;
        };
        if !is_prehashed(&update.signature) {
            tracing::warn!(code = "updater_signature_invalid", version);
            return DownloadResult::BadSignature;
        }
        let receiving = Receiving::begin(&self.archives);
        let bytes = match self.fetch(&update, progress).await {
            Ok(bytes) => bytes,
            Err(Refusal::Plugin(error)) if is_bad_signature(&error) => {
                tracing::warn!(code = "updater_signature_invalid", version);
                return DownloadResult::BadSignature;
            }
            Err(Refusal::Plugin(_) | Refusal::TooLarge) => {
                self.log_failure(CheckFailure::Download);
                return DownloadResult::Failed;
            }
        };
        let (cache, archives) = (self.cache.clone(), Arc::clone(&self.archives));
        let number = receiving.number;
        spawn_blocking(move || keep(&cache, &archives, number, update, &bytes))
            .await
            .unwrap_or(DownloadResult::Failed)
    }

    fn install_pending(&self, then: AfterInstall) -> Result<(), InstallFailure> {
        let (update, path) = {
            let mut held = lock(&self.archives);
            held.receiving = None;
            let pending = held.pending.as_ref();
            let pending = pending.ok_or(InstallFailure::ArchiveMissing)?;
            (pending.update.clone(), pending.path.clone())
        };
        let bytes = self.cache.read(&path).map_err(|error| {
            tracing::warn!(code = "updater_cache_failed", error = %error);
            InstallFailure::ArchiveMissing
        })?;
        let version = update.version.clone();
        update
            .restart_after_install(then == AfterInstall::Restart)
            .install(bytes)
            .map_err(|error| self.install_failure(&error, &version))
    }

    fn install_failure(&self, error: &Error, version: &str) -> InstallFailure {
        if is_bad_signature(error) {
            tracing::warn!(code = "updater_signature_invalid", version);
            return InstallFailure::Signature;
        }
        if self.exit_work.has_run() {
            return InstallFailure::InstallerNotStarted;
        }
        let kind = match error {
            Error::Io(error) => Some(error.kind()),
            _ => None,
        };
        let is_app_moved = matches!(error, Error::PreviousAppNotRestored(_));
        tracing::warn!(code = "updater_replace_failed", kind = ?kind, is_app_moved);
        InstallFailure::Replace
    }
}

impl<R: Runtime> UpdateTransport for PluginTransport<R> {
    fn check(&self) -> BoxFuture<'_, Result<Option<Offer>, CheckFailure>> {
        Box::pin(self.look_for_update())
    }

    fn download(&self, version: &str, progress: ProgressSink) -> BoxFuture<'_, DownloadResult> {
        Box::pin(self.receive(version.to_owned(), progress))
    }

    fn install(&self, then: AfterInstall) -> Result<(), InstallFailure> {
        self.install_pending(then).inspect_err(|_| self.discard())
    }

    fn discard(&self) {
        let pending = lock(&self.archives).pending.take();
        if let Some(pending) = pending {
            self.cache.remove(&pending.path);
        }
    }
}
