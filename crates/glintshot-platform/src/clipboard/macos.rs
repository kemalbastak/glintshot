use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use block2::RcBlock;
use glintshot_core::clipboard::{
    ChangeToken, ClipSample, ClipSubscription, ClipTick, ClipboardBackend, ClipboardError,
    ClipboardEvents, ClipboardFormat, ClipboardRead, ClipboardWrite, PrivacyMarkers,
};
use glintshot_core::errors::PlatformError;
use glintshot_core::history::encode_files;
use glintshot_core::history::limits::MAX_FILES_PER_ITEM;
use glintshot_core::spans::SPAN_CLIPBOARD_WRITE;
use glintshot_core::system::AppIdentity;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::sel;
use objc2_app_kit::{
    NSPasteboard, NSPasteboardAccessBehavior, NSPasteboardType, NSPasteboardTypeFileURL,
    NSPasteboardTypeHTML, NSPasteboardTypePNG, NSPasteboardTypeRTF, NSPasteboardTypeString,
    NSPasteboardTypeTIFF, NSPasteboardWriting, NSRunningApplication, NSWorkspace,
    NSWorkspaceApplicationKey, NSWorkspaceDidActivateApplicationNotification,
};
use objc2_foundation::{NSArray, NSData, NSNotification, NSString, NSURL};

use super::front_app::{FrontApp, SampleMoment};
use super::{EntryType, log_read, run_tick, writable_entries, written_files};
use crate::app_info::identity;
use crate::main_thread::{MainThreadRunner, on_main, poll_on_main};

const TICK_EVERY: Duration = Duration::from_millis(250);
const MAX_GAP_MS: u64 = 1_000;
const TICK_THREAD: &str = "clip-tick";
const TRANSIENT_TYPE: &str = "org.nspasteboard.TransientType";
const CONCEALED_TYPE: &str = "org.nspasteboard.ConcealedType";

type OpenPasteboard = Arc<dyn Fn() -> Retained<NSPasteboard> + Send + Sync>;

pub struct PasteboardBackend {
    runner: Arc<dyn MainThreadRunner>,
    open: OpenPasteboard,
}

impl PasteboardBackend {
    pub fn new(runner: Arc<dyn MainThreadRunner>) -> Self {
        Self {
            runner,
            open: Arc::new(NSPasteboard::generalPasteboard),
        }
    }

    fn on_pasteboard<R: Send + 'static>(
        &self,
        operation: &'static str,
        job: impl FnOnce(&NSPasteboard) -> R + Send + 'static,
    ) -> Result<R, PlatformError> {
        let open = Arc::clone(&self.open);
        on_main(self.runner.as_ref(), operation, move || job(&open()))
    }
}

fn access_behavior(pasteboard: &NSPasteboard) -> Option<NSPasteboardAccessBehavior> {
    pasteboard
        .respondsToSelector(sel!(accessBehavior))
        .then(|| pasteboard.accessBehavior())
}

fn check_access(behavior: Option<NSPasteboardAccessBehavior>) -> Result<(), ClipboardError> {
    match behavior {
        Some(NSPasteboardAccessBehavior::AlwaysDeny) => Err(ClipboardError::Denied),
        _ => Ok(()),
    }
}

fn known_types() -> [(ClipboardFormat, &'static NSPasteboardType); 6] {
    unsafe {
        [
            (ClipboardFormat::PlainText, NSPasteboardTypeString),
            (ClipboardFormat::Html, NSPasteboardTypeHTML),
            (ClipboardFormat::Rtf, NSPasteboardTypeRTF),
            (ClipboardFormat::Png, NSPasteboardTypePNG),
            (ClipboardFormat::Tiff, NSPasteboardTypeTIFF),
            (ClipboardFormat::FileUrls, NSPasteboardTypeFileURL),
        ]
    }
}

fn format_of(offered: &NSPasteboardType) -> ClipboardFormat {
    known_types()
        .into_iter()
        .find_map(|(format, known)| (known == offered).then_some(format))
        .unwrap_or_else(|| ClipboardFormat::Custom(offered.to_string()))
}

fn offered_formats(pasteboard: &NSPasteboard) -> Vec<ClipboardFormat> {
    pasteboard
        .types()
        .map(|types| types.iter().map(|offered| format_of(&offered)).collect())
        .unwrap_or_default()
}

fn read_from(
    pasteboard: &NSPasteboard,
    format: &ClipboardFormat,
    max_len: usize,
) -> Result<Option<ClipboardRead>, ClipboardError> {
    check_access(access_behavior(pasteboard))?;
    let Some(offered) = pasteboard
        .types()
        .and_then(|types| types.iter().find(|offered| format_of(offered) == *format))
    else {
        return Ok(None);
    };
    if *format == ClipboardFormat::FileUrls {
        let list = encode_files(&offered_files(pasteboard));
        return Ok(
            (!list.is_empty()).then(|| ClipboardRead::limited(format, list.as_bytes(), max_len))
        );
    }
    let data = pasteboard
        .dataForType(&offered)
        .ok_or(ClipboardError::Unavailable)?;
    let content = unsafe { data.as_bytes_unchecked() };
    Ok(Some(ClipboardRead::limited(format, content, max_len)))
}

fn offered_files(pasteboard: &NSPasteboard) -> Vec<PathBuf> {
    let Some(items) = pasteboard.pasteboardItems() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let address = item.stringForType(unsafe { NSPasteboardTypeFileURL })?;
            let url = NSURL::URLWithString(&address)?;
            let path = url.filePathURL()?.path()?;
            Some(PathBuf::from(path.to_string()))
        })
        .take(MAX_FILES_PER_ITEM)
        .collect()
}

fn write_to(
    pasteboard: &NSPasteboard,
    entries: Vec<(EntryType, Vec<u8>)>,
    markers: PrivacyMarkers,
) -> Result<ChangeToken, ClipboardError> {
    pasteboard.clearContents();
    let files = entries
        .iter()
        .find(|(kind, _)| *kind == EntryType::Files)
        .and_then(|(_, list)| written_files(list));
    if let Some(files) = files
        && !pasteboard.writeObjects(&file_urls(&files))
    {
        return Err(ClipboardError::WriteRejected);
    }
    for marker in marker_types(markers) {
        put(pasteboard, Vec::new(), &NSString::from_str(marker))?;
    }
    for (kind, bytes) in entries {
        let pasteboard_type = match kind {
            EntryType::Png => unsafe { NSPasteboardTypePNG },
            EntryType::Tiff => unsafe { NSPasteboardTypeTIFF },
            EntryType::Text => unsafe { NSPasteboardTypeString },
            EntryType::Html => unsafe { NSPasteboardTypeHTML },
            EntryType::Rtf => unsafe { NSPasteboardTypeRTF },
            EntryType::Files => continue,
        };
        put(pasteboard, bytes, pasteboard_type)?;
    }
    Ok(change_token(pasteboard))
}

fn put(
    pasteboard: &NSPasteboard,
    bytes: Vec<u8>,
    pasteboard_type: &NSPasteboardType,
) -> Result<(), ClipboardError> {
    let data = NSData::from_vec(bytes);
    if pasteboard.setData_forType(Some(&data), pasteboard_type) {
        Ok(())
    } else {
        Err(ClipboardError::WriteRejected)
    }
}

fn marker_types(markers: PrivacyMarkers) -> impl Iterator<Item = &'static str> {
    let any = markers != PrivacyMarkers::default();
    any.then_some(TRANSIENT_TYPE)
        .into_iter()
        .chain(markers.concealed.then_some(CONCEALED_TYPE))
}

fn file_urls(files: &[PathBuf]) -> Retained<NSArray<ProtocolObject<dyn NSPasteboardWriting>>> {
    let urls: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = files
        .iter()
        .filter_map(|file| CString::new(file.as_os_str().as_bytes()).ok())
        .map(|path| ProtocolObject::from_retained(file_url(&path)))
        .collect();
    NSArray::from_retained_slice(&urls)
}

fn file_url(path: &CStr) -> Retained<NSURL> {
    let path = NonNull::from(path).cast();
    unsafe {
        NSURL::fileURLWithFileSystemRepresentation_isDirectory_relativeToURL(path, false, None)
    }
}

fn change_token(pasteboard: &NSPasteboard) -> ChangeToken {
    ChangeToken(pasteboard.changeCount() as i64)
}

impl ClipboardBackend for PasteboardBackend {
    fn change_token(&self) -> Result<ChangeToken, ClipboardError> {
        Ok(self.on_pasteboard("clipboard_change_token", change_token)?)
    }

    fn available_formats(&self) -> Result<Vec<ClipboardFormat>, ClipboardError> {
        Ok(self.on_pasteboard("clipboard_formats", offered_formats)?)
    }

    fn read(
        &self,
        format: &ClipboardFormat,
        max_len: usize,
    ) -> Result<Option<ClipboardRead>, ClipboardError> {
        let wanted = format.clone();
        let outcome = self
            .on_pasteboard("clipboard_read", move |pasteboard| {
                read_from(pasteboard, &wanted, max_len)
            })
            .map_err(ClipboardError::from)
            .flatten();
        log_read(format, &outcome);
        outcome
    }

    fn write(&self, data: &ClipboardWrite<'_>) -> Result<ChangeToken, ClipboardError> {
        let entries: Vec<(EntryType, Vec<u8>)> = writable_entries(data)?
            .into_iter()
            .map(|(kind, bytes)| (kind, bytes.to_vec()))
            .collect();
        let markers = data.markers;
        let span = tracing::info_span!(SPAN_CLIPBOARD_WRITE, entries = entries.len());
        let _entered = span.enter();
        self.on_pasteboard("clipboard_write", move |pasteboard| {
            write_to(pasteboard, entries, markers)
        })?
    }
}

pub struct PasteboardEvents {
    runner: Arc<dyn MainThreadRunner>,
    front: Arc<FrontApp>,
}

impl PasteboardEvents {
    pub fn new(runner: Arc<dyn MainThreadRunner>) -> Self {
        let front = Arc::new(FrontApp::default());
        announce_activations(&front);
        Self { runner, front }
    }
}

fn announce_activations(front: &Arc<FrontApp>) {
    let front = Arc::downgrade(front);
    let block = RcBlock::new(move |note: NonNull<NSNotification>| {
        if let Some(front) = front.upgrade() {
            front.announce(activated_pid(unsafe { note.as_ref() }));
        }
    });
    let observer = unsafe {
        NSWorkspace::sharedWorkspace()
            .notificationCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceDidActivateApplicationNotification),
                None,
                None,
                &block,
            )
    };
    std::mem::forget(observer);
}

fn activated_pid(note: &NSNotification) -> Option<i32> {
    let info = note.userInfo()?;
    let app = info.objectForKey(unsafe { NSWorkspaceApplicationKey })?;
    let app = app.downcast::<NSRunningApplication>().ok()?;
    Some(app.processIdentifier())
}

fn known_app(
    known: Option<AppIdentity>,
    pid: i32,
    resolve: impl FnOnce() -> Option<AppIdentity>,
) -> Option<AppIdentity> {
    known.filter(|app| app.pid == pid).or_else(resolve)
}

fn app_in_front(known: Option<AppIdentity>) -> Option<AppIdentity> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    known_app(known, app.processIdentifier(), || identity(&app))
}

fn start_ticks(every: Duration, tick: ClipTick) -> Result<Sender<()>, PlatformError> {
    let (guard, dropped) = channel();
    thread::Builder::new()
        .name(TICK_THREAD.to_owned())
        .spawn(move || run_ticks(every, &tick, &dropped))
        .map_err(|_| PlatformError::Unavailable {
            operation: "clip_tick_thread",
        })?;
    Ok(guard)
}

fn run_ticks(every: Duration, tick: &ClipTick, dropped: &Receiver<()>) {
    let mut next = Instant::now() + every;
    loop {
        let wait = next.saturating_duration_since(Instant::now());
        if dropped.recv_timeout(wait) != Err(RecvTimeoutError::Timeout) {
            return;
        }
        run_tick(tick);
        next += every;
        let now = Instant::now();
        if next < now {
            next = now + every;
        }
    }
}

impl ClipboardEvents for PasteboardEvents {
    fn subscribe(&self, tick: ClipTick) -> Result<ClipSubscription, PlatformError> {
        Ok(ClipSubscription {
            max_gap_ms: Some(MAX_GAP_MS),
            guard: Box::new(start_ticks(TICK_EVERY, tick)?),
        })
    }

    fn sample(&self) -> Result<ClipSample, PlatformError> {
        let front = Arc::clone(&self.front);
        let is_tick = thread::current().name() == Some(TICK_THREAD);
        poll_on_main(self.runner.as_ref(), "clipboard_sample", move || {
            let token = change_token(&NSPasteboard::generalPasteboard());
            let moment = SampleMoment {
                token,
                now: Instant::now(),
                is_tick,
            };
            ClipSample {
                token,
                apps: front.at(moment, app_in_front).into_iter().collect(),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use glintshot_core::clipboard::mock::MockClipboard;
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_foundation::NSDictionary;
    use tracing::Level;

    use super::super::front_app::Activation;
    use super::*;
    use crate::main_thread::{MainJob, QueuedRunner};
    use crate::trace_capture::capture_trace_at;

    const LIMIT: usize = 1 << 20;

    type Entry<'a> = (ClipboardFormat, &'a [u8]);

    fn inline() -> Arc<dyn MainThreadRunner> {
        Arc::new(QueuedRunner::new(
            Arc::new(|job: MainJob| {
                job();
                Ok(())
            }),
            Arc::new(|| true),
        ))
    }

    struct TestBoard(String);

    impl TestBoard {
        fn new() -> Self {
            Self(NSPasteboard::pasteboardWithUniqueName().name().to_string())
        }

        fn pasteboard(&self) -> Retained<NSPasteboard> {
            NSPasteboard::pasteboardWithName(&NSString::from_str(&self.0))
        }

        fn backend(&self) -> PasteboardBackend {
            let name = self.0.clone();
            PasteboardBackend {
                runner: inline(),
                open: Arc::new(move || {
                    NSPasteboard::pasteboardWithName(&NSString::from_str(&name))
                }),
            }
        }
    }

    impl Drop for TestBoard {
        fn drop(&mut self) {
            let pasteboard = self.pasteboard();
            let () = unsafe { msg_send![&pasteboard, releaseGlobally] };
        }
    }

    fn custom(name: &str) -> ClipboardFormat {
        ClipboardFormat::Custom(name.to_owned())
    }

    fn write(
        backend: &dyn ClipboardBackend,
        entries: &[Entry<'_>],
        markers: PrivacyMarkers,
    ) -> Result<ChangeToken, ClipboardError> {
        backend.write(&ClipboardWrite {
            entries: entries.to_vec(),
            markers,
        })
    }

    fn bytes(backend: &dyn ClipboardBackend, format: &ClipboardFormat) -> Option<Vec<u8>> {
        backend.read(format, LIMIT).unwrap().map(|read| read.bytes)
    }

    #[test]
    fn every_format_is_listed_and_read_back() {
        let board = TestBoard::new();
        let backend = board.backend();
        let entries: [(ClipboardFormat, &[u8]); 5] = [
            (ClipboardFormat::PlainText, "ışık\nl2".as_bytes()),
            (ClipboardFormat::Html, "<b>ışık</b>".as_bytes()),
            (ClipboardFormat::Rtf, b"{\\rtf1 a}"),
            (ClipboardFormat::Png, b"\x89PNG-bytes"),
            (ClipboardFormat::Tiff, b"II*\0-bytes"),
        ];
        let token = write(&backend, &entries, PrivacyMarkers::default()).unwrap();
        assert_eq!(backend.change_token(), Ok(token));

        let formats = backend.available_formats().unwrap();
        for (format, content) in &entries {
            assert!(formats.contains(format), "{format:?} {formats:?}");
            assert_eq!(bytes(&backend, format).as_deref(), Some(*content));
        }
        assert!(!formats.contains(&ClipboardFormat::FileUrls));
        assert_eq!(backend.read(&ClipboardFormat::FileUrls, LIMIT), Ok(None));
        assert_eq!(backend.read(&custom("app.other"), LIMIT), Ok(None));
    }

    #[test]
    fn files_are_read_back_in_order_next_to_other_formats() {
        let board = TestBoard::new();
        let backend = board.backend();
        let list = "/tmp/a b.txt\n/tmp/ç%20#.txt\n/tmp/folder";
        let entries = [
            (ClipboardFormat::PlainText, &b"names"[..]),
            (ClipboardFormat::FileUrls, list.as_bytes()),
        ];
        let markers = PrivacyMarkers {
            transient: true,
            ..PrivacyMarkers::default()
        };
        write(&backend, &entries, markers).unwrap();

        assert_eq!(
            bytes(&backend, &ClipboardFormat::FileUrls),
            Some(list.as_bytes().to_vec())
        );
        assert_eq!(
            bytes(&backend, &ClipboardFormat::PlainText),
            Some(b"names".to_vec())
        );
        assert_eq!(board.pasteboard().pasteboardItems().unwrap().len(), 3);
        let formats = backend.available_formats().unwrap();
        assert!(formats.contains(&ClipboardFormat::FileUrls), "{formats:?}");
        assert!(formats.contains(&custom(TRANSIENT_TYPE)), "{formats:?}");
    }

    #[test]
    fn markers_are_written_as_empty_types() {
        let board = TestBoard::new();
        let backend = board.backend();
        let text = [(ClipboardFormat::PlainText, &b"secret"[..])];
        let transient = custom("org.nspasteboard.TransientType");
        let concealed = custom("org.nspasteboard.ConcealedType");
        let cases = [
            (true, true, Some(Vec::new()), Some(Vec::new())),
            (true, false, Some(Vec::new()), None),
            (false, false, None, None),
        ];
        for (is_transient, is_concealed, transient_data, concealed_data) in cases {
            let markers = PrivacyMarkers {
                transient: is_transient,
                concealed: is_concealed,
                exclude_from_history: false,
            };
            write(&backend, &text, markers).unwrap();
            let formats = backend.available_formats().unwrap();
            assert_eq!(formats.contains(&transient), is_transient);
            assert_eq!(formats.contains(&concealed), is_concealed);
            assert_eq!(bytes(&backend, &transient), transient_data);
            assert_eq!(bytes(&backend, &concealed), concealed_data);
            assert_eq!(
                bytes(&backend, &ClipboardFormat::PlainText),
                Some(b"secret".to_vec())
            );
        }
    }

    #[test]
    fn markers_of_other_apps_are_reported_by_name() {
        let board = TestBoard::new();
        for name in [
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
            "org.nspasteboard.AutoGeneratedType",
        ] {
            let pasteboard = board.pasteboard();
            pasteboard.clearContents();
            let empty = NSData::from_vec(Vec::new());
            assert!(pasteboard.setData_forType(Some(&empty), &NSString::from_str(name)));
            assert_eq!(board.backend().available_formats(), Ok(vec![custom(name)]));
        }
    }

    #[test]
    fn a_cleared_pasteboard_offers_nothing() {
        let board = TestBoard::new();
        let backend = board.backend();
        let text = [(ClipboardFormat::PlainText, &b"old"[..])];
        write(&backend, &text, PrivacyMarkers::default()).unwrap();
        assert_eq!(
            bytes(&backend, &ClipboardFormat::PlainText),
            Some(b"old".to_vec())
        );
        board.pasteboard().clearContents();
        assert_eq!(backend.available_formats(), Ok(Vec::new()));
        for format in [ClipboardFormat::PlainText, ClipboardFormat::FileUrls] {
            assert_eq!(backend.read(&format, LIMIT), Ok(None));
        }
    }

    fn check_contract(
        backend: &dyn ClipboardBackend,
        copy: &dyn Fn(&[Entry<'_>]),
        offer_unreadable_text: &dyn Fn(),
    ) {
        let before = backend.change_token().unwrap();
        copy(&[
            (ClipboardFormat::PlainText, "abcé".as_bytes()),
            (ClipboardFormat::Png, b"123456"),
        ]);
        assert!(backend.change_token().unwrap() > before);
        let read = |format, max_len| {
            let read = backend.read(&format, max_len).unwrap();
            read.map(|read| (read.bytes, read.full_len))
        };
        assert_eq!(
            read(ClipboardFormat::PlainText, 5),
            Some(("abcé".into(), 5))
        );
        assert_eq!(
            read(ClipboardFormat::PlainText, 4),
            Some((b"abc".to_vec(), 5))
        );
        assert_eq!(read(ClipboardFormat::Png, 6), Some((b"123456".to_vec(), 6)));
        assert_eq!(read(ClipboardFormat::Png, 5), Some((Vec::new(), 6)));
        assert_eq!(read(ClipboardFormat::Rtf, 9), None);

        offer_unreadable_text();
        assert_eq!(
            backend.read(&ClipboardFormat::PlainText, 9),
            Err(ClipboardError::Unavailable)
        );
    }

    #[test]
    fn the_mock_and_the_pasteboard_read_the_same_way() {
        let mock = MockClipboard::default();
        check_contract(
            &mock,
            &|entries| {
                let owned = entries.iter().map(|(f, b)| (f.clone(), b.to_vec()));
                mock.copy(owned.collect());
            },
            &|| mock.set_read_fail(Some(ClipboardError::Unavailable)),
        );

        let board = TestBoard::new();
        check_contract(
            &board.backend(),
            &|entries| {
                write(&board.backend(), entries, PrivacyMarkers::default()).unwrap();
            },
            &|| {
                let types = NSArray::from_slice(&[unsafe { NSPasteboardTypeString }]);
                unsafe { board.pasteboard().declareTypes_owner(&types, None) };
            },
        );
    }

    #[test]
    fn only_a_denied_pasteboard_stops_a_read() {
        assert_eq!(
            check_access(Some(NSPasteboardAccessBehavior::AlwaysDeny)),
            Err(ClipboardError::Denied)
        );
        assert_eq!(check_access(Some(NSPasteboardAccessBehavior::Ask)), Ok(()));
        assert_eq!(check_access(None), Ok(()));
    }

    #[test]
    fn invalid_writes_never_reach_the_pasteboard() {
        let backend = PasteboardBackend::new(inline());
        let before = backend.change_token().unwrap();
        for entry in [
            (ClipboardFormat::FileUrls, &b"\n"[..]),
            (custom("app.private"), &b"a"[..]),
        ] {
            assert_eq!(
                write(&backend, &[entry], PrivacyMarkers::default()),
                Err(ClipboardError::WriteRejected)
            );
        }
        assert_eq!(backend.change_token().unwrap(), before);
    }

    #[test]
    fn a_write_replaces_what_was_there() {
        let board = TestBoard::new();
        let backend = board.backend();
        let image = [(ClipboardFormat::Png, &[1_u8, 2, 3][..])];
        write(&backend, &image, PrivacyMarkers::default()).unwrap();
        let text = [(ClipboardFormat::PlainText, &b"text"[..])];
        write(&backend, &text, PrivacyMarkers::default()).unwrap();
        let read = board
            .pasteboard()
            .stringForType(unsafe { NSPasteboardTypeString });
        assert_eq!(read.unwrap().to_string(), "text");
        assert!(
            board
                .pasteboard()
                .dataForType(unsafe { NSPasteboardTypePNG })
                .is_none()
        );
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_millis(500);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn ticks_come_one_at_a_time_until_the_guard_is_dropped() {
        let ticks = Arc::new(AtomicUsize::new(0));
        let running = Arc::new(AtomicBool::new(false));
        let overlapped = Arc::new(AtomicBool::new(false));
        let (count, busy, both) = (ticks.clone(), running.clone(), overlapped.clone());
        let tick: ClipTick = Arc::new(move || {
            assert_eq!(thread::current().name(), Some("clip-tick"));
            if busy.swap(true, Ordering::SeqCst) {
                both.store(true, Ordering::SeqCst);
            }
            thread::sleep(Duration::from_millis(15));
            busy.store(false, Ordering::SeqCst);
            count.fetch_add(1, Ordering::SeqCst);
        });
        let thread_owns = Arc::downgrade(&tick);
        let guard = start_ticks(Duration::from_millis(5), tick).unwrap();
        wait_until("no ticks", || ticks.load(Ordering::SeqCst) >= 3);

        drop(guard);
        wait_until("the thread still runs", || thread_owns.strong_count() == 0);
        let after = ticks.load(Ordering::SeqCst);
        thread::sleep(Duration::from_millis(30));
        assert_eq!(ticks.load(Ordering::SeqCst), after);
        assert!(!overlapped.load(Ordering::SeqCst));
    }

    #[test]
    fn a_sample_is_one_main_thread_job_and_recovers_from_a_busy_one() {
        let jobs = Arc::new(AtomicUsize::new(0));
        let busy = Arc::new(AtomicBool::new(true));
        let (count, refuse) = (jobs.clone(), busy.clone());
        let unavailable = PlatformError::Unavailable {
            operation: "main_thread",
        };
        let runner = QueuedRunner::new(
            Arc::new(move |job: MainJob| {
                if refuse.swap(false, Ordering::SeqCst) {
                    return Err(unavailable);
                }
                count.fetch_add(1, Ordering::SeqCst);
                job();
                Ok(())
            }),
            Arc::new(|| false),
        );
        let events = PasteboardEvents::new(Arc::new(runner));
        assert_eq!(events.sample(), Err(unavailable));
        let sample = events.sample().unwrap();
        assert_eq!(jobs.load(Ordering::SeqCst), 1);
        let count = NSPasteboard::generalPasteboard().changeCount() as i64;
        assert!((0..=count).contains(&sample.token.0), "{sample:?}");
    }

    #[test]
    fn only_ticks_reuse_the_app_and_an_activation_is_announced() {
        let events = Arc::new(PasteboardEvents::new(inline()));
        let earlier = AppIdentity {
            pid: i32::MAX,
            name: "earlier".to_owned(),
            app_id: None,
        };
        let seen = SampleMoment {
            token: change_token(&NSPasteboard::generalPasteboard()),
            now: Instant::now() - Duration::from_secs(2),
            is_tick: true,
        };
        events.front.at(seen, |_| Some(earlier.clone()));
        let ticking = Arc::clone(&events);
        let tick = thread::Builder::new()
            .name(TICK_THREAD.to_owned())
            .spawn(move || ticking.sample().unwrap())
            .unwrap()
            .join()
            .unwrap();
        assert!(tick.token != seen.token || tick.apps == [earlier.clone()]);
        assert!(!events.sample().unwrap().apps.contains(&earlier));

        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        let name = unsafe { NSWorkspaceDidActivateApplicationNotification };
        let own = NSRunningApplication::currentApplication();
        let pid = own.processIdentifier();
        let key = unsafe { NSWorkspaceApplicationKey };
        let info = NSDictionary::from_slices(&[key], &[own.as_ref() as &AnyObject]);
        let info = unsafe { info.cast_unchecked::<AnyObject, AnyObject>() };

        unsafe { center.postNotificationName_object_userInfo(name, None, Some(info)) };
        assert_eq!(events.front.activation(), Activation::Announced(Some(pid)));
        unsafe { center.postNotificationName_object(name, None) };
        assert_eq!(events.front.activation(), Activation::Announced(None));
    }

    #[test]
    fn a_sample_leaves_no_line_at_the_default_log_level() {
        let events = PasteboardEvents::new(inline());
        let (_, quiet) = capture_trace_at(Level::INFO, || events.sample().unwrap());
        assert_eq!(quiet, "");
        let (_, trace) = capture_trace_at(Level::DEBUG, || events.sample().unwrap());
        assert!(
            trace.contains("main_thread{op=\"clipboard_sample\" main_thread_ms="),
            "{trace}"
        );
    }

    #[test]
    fn an_app_is_resolved_again_only_when_the_pid_changes() {
        let app = |pid| AppIdentity {
            pid,
            name: format!("app {pid}"),
            app_id: None,
        };
        let resolved = AtomicUsize::new(0);
        let ask = |known, pid| {
            known_app(known, pid, || {
                resolved.fetch_add(1, Ordering::SeqCst);
                Some(app(pid))
            })
        };
        assert_eq!(ask(None, 7), Some(app(7)));
        assert_eq!(ask(Some(app(7)), 7), Some(app(7)));
        assert_eq!(resolved.load(Ordering::SeqCst), 1);
        assert_eq!(ask(Some(app(7)), 8), Some(app(8)));
        assert_eq!(resolved.load(Ordering::SeqCst), 2);
    }
}
