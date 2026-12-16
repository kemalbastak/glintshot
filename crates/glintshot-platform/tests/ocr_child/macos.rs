#![cfg_attr(
    target_os = "macos",
    allow(
        clippy::expect_used,
        clippy::panic,
        clippy::print_stderr,
        clippy::print_stdout,
        clippy::unwrap_used
    )
)]

#[cfg(target_os = "macos")]
mod live {
    use std::env;
    use std::ffi::OsString;
    use std::fs;
    use std::io::{self, Write};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::PathBuf;
    use std::process::{Command, ExitCode, Output, Stdio};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread;
    use std::time::{Duration, Instant};

    use glintshot_core::geometry::PhysRect;
    use glintshot_core::history::{PictureFailed, PictureLanguages, PictureReader};
    use glintshot_core::i18n::Locale;
    use glintshot_core::image_ops::{PngSpeed, encode_png};
    use glintshot_core::ocr::mock::{MockOcr, OcrScript};
    use glintshot_core::ocr::{
        OCR_MAX_TEXT_BYTES, OcrEngine, OcrError, OcrLine, OcrOutput, OcrRequest,
    };
    use glintshot_core::redact::Redacted;
    use glintshot_platform::ocr::{ChildReader, run_child, run_child_within};
    use tempfile::TempDir;

    const CHILD: &str = "child";
    const SENTINEL: &str = "SENTINEL-7f3a";
    const PAGE: &str = "Işık, çiğdem ve öğün\nsecond line 🦊 ünïcode";
    const HEADER_MAX: usize = 4 * 1024;
    const PICTURE_MAX: usize = 256 * 1024 * 1024;
    const BIG: usize = 60 * 1024 * 1024;
    const SHORT: Duration = Duration::from_millis(300);
    const STOPPED_WITHIN: Duration = Duration::from_millis(100);
    const RUNS: usize = 20;

    type Answer = Result<Option<String>, PictureFailed>;

    fn output(text: &str) -> OcrOutput {
        let line = |(index, text): (usize, &str)| OcrLine {
            text: Redacted::new(text.to_owned()),
            bounds: PhysRect {
                x: 0,
                y: index as i32 * 30,
                width: 90,
                height: 20,
            },
            words: Vec::new(),
        };
        OcrOutput {
            lines: text.split('\n').enumerate().map(line).collect(),
        }
    }

    fn engine(answer: Result<OcrOutput, OcrError>) -> MockOcr {
        MockOcr::new(vec!["en-US".to_owned()], answer)
    }

    struct EchoEngine;

    impl OcrEngine for EchoEngine {
        fn supported_languages(&self) -> Result<Vec<String>, OcrError> {
            Ok(["en-US", "de-DE", "tr-TR"].map(str::to_owned).to_vec())
        }

        fn max_side(&self) -> Result<u32, OcrError> {
            Ok(2_048)
        }

        fn recognize(
            &self,
            request: &OcrRequest<'_>,
            _cancelled: &(dyn Fn() -> bool + Sync),
        ) -> Result<OcrOutput, OcrError> {
            let PhysRect { width, height, .. } = request.tile;
            let (languages, last) = (request.languages.join(","), request.pixels.last());
            Ok(output(&format!("{languages} {width}x{height} {last:?}")))
        }
    }

    fn hang() -> ! {
        loop {
            thread::park();
        }
    }

    fn write(bytes: &[u8]) {
        let mut out = io::stdout().lock();
        out.write_all(bytes).and_then(|()| out.flush()).unwrap();
    }

    fn print(bytes: &[u8]) -> ExitCode {
        write(bytes);
        ExitCode::SUCCESS
    }

    fn print_text(text: &str) -> ExitCode {
        print(&[&[0], text.as_bytes()].concat())
    }

    fn seen_by_the_child() -> String {
        let files: Vec<_> = fs::read_dir(env::temp_dir())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        let variables: Vec<_> = env::vars_os().collect();
        format!("{:?} {variables:?} {files:?}", env::args_os())
    }

    fn act(mode: &str) -> ExitCode {
        match mode {
            "page" => run_child(&engine(Ok(output(PAGE)))),
            "echo" => run_child(&EchoEngine),
            "blank" => run_child(&engine(Ok(OcrOutput::default()))),
            "no-engine" => run_child(&engine(Err(OcrError::NoEngine))),
            "no-language" => run_child(&engine(Err(OcrError::LanguageUnavailable))),
            "engine-error" => run_child(&engine(Err(OcrError::Cancelled))),
            "panic" | "hang" => {
                let engine = engine(Ok(OcrOutput::default()));
                engine.push_script(if mode == "hang" {
                    OcrScript::Hang
                } else {
                    OcrScript::Panic
                });
                run_child_within(&engine, |_, _| SHORT)
            }
            "deaf" => hang(),
            "exit-1" => {
                write(b"\0text");
                ExitCode::FAILURE
            }
            "silent" => print(&[]),
            "unknown-status" => print(b"\x04text"),
            "empty-with-text" => print(b"\x01text"),
            "text-without-text" => print(&[0]),
            "broken-utf8" => print(b"\0te\xffxt"),
            "longest" => print_text(&"x".repeat(OCR_MAX_TEXT_BYTES)),
            "too-long" => print_text(&"x".repeat(OCR_MAX_TEXT_BYTES + 1)),
            "early" => {
                write(&[&[0], "x".repeat(1024 * 1024).as_bytes()].concat());
                let read = io::copy(&mut io::stdin().lock(), &mut io::sink()).unwrap();
                print(format!(" {read}").as_bytes())
            }
            "sentinel" => print_text(SENTINEL),
            "sentinel-broken" => print(&[&[0xff], SENTINEL.as_bytes()].concat()),
            "look" => {
                io::copy(&mut io::stdin().lock(), &mut io::sink()).unwrap();
                print_text(&seen_by_the_child())
            }
            "look-from-a-parent" => {
                let png = [&png(8, 8)[..], SENTINEL.as_bytes()].concat();
                let languages = PictureLanguages {
                    app: Locale::En,
                    system: vec![SENTINEL.to_owned()],
                };
                let seen = reader("look").read(&png, &languages, &|| true);
                print(seen.unwrap().unwrap().expose().as_bytes())
            }
            unknown => panic!("{unknown}"),
        }
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let rgba = vec![7; (width * height * 4) as usize];
        encode_png(&rgba, width, height, PngSpeed::Fast).unwrap()
    }

    fn crc32(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(u32::MAX, |crc, byte| {
            (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
                (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
            })
        })
    }

    fn png_that_claims(width: u32, height: u32) -> Vec<u8> {
        let mut png = png(8, 8);
        png[16..20].copy_from_slice(&width.to_be_bytes());
        png[20..24].copy_from_slice(&height.to_be_bytes());
        let crc = crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        png
    }

    fn this_program() -> PathBuf {
        env::current_exe().unwrap()
    }

    fn arguments(mode: &str) -> Vec<OsString> {
        [CHILD, mode].map(OsString::from).to_vec()
    }

    fn reader(mode: &str) -> ChildReader {
        ChildReader::with_command(this_program(), arguments(mode))
    }

    fn english() -> PictureLanguages {
        PictureLanguages {
            app: Locale::En,
            system: Vec::new(),
        }
    }

    fn read_with(reader: &ChildReader, png: &[u8]) -> Answer {
        reader
            .read(png, &english(), &|| true)
            .map(|text| text.map(Redacted::into_inner))
    }

    fn read(mode: &str) -> Answer {
        read_with(&reader(mode), &png(8, 8))
    }

    fn text(text: &str) -> Answer {
        Ok(Some(text.to_owned()))
    }

    fn request(header: &[u8], png: &[u8]) -> Vec<u8> {
        let length = u32::try_from(header.len()).unwrap().to_le_bytes();
        [&length, header, png].concat()
    }

    const HEADER: &[u8] = br#"{"app":"en","system":[]}"#;

    fn run_raw(mode: &str, input: &[u8]) -> Output {
        let mut child = Command::new(this_program())
            .args(arguments(mode))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let sent = child.stdin.take().unwrap().write_all(input);
        if let Err(error) = sent {
            assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        }
        child.wait_with_output().unwrap()
    }

    fn child_reads() {
        assert_eq!(read("page"), text(PAGE));
        assert_eq!(read("blank"), Ok(None));
        assert_eq!(read_with(&reader("page"), &png(2, 100)), Ok(None));
        assert_eq!(read_with(&reader("page"), &png(100, 2)), Ok(None));
        assert_eq!(read("no-engine"), Err(PictureFailed::NoEngine));
        assert_eq!(read("no-language"), Err(PictureFailed::NoEngine));
        assert_eq!(read("engine-error"), Err(PictureFailed::Failed));

        let languages = PictureLanguages {
            app: Locale::Tr,
            system: vec!["de-AT".to_owned(), "en-GB".to_owned()],
        };
        let echo = reader("echo").read(&png(40, 30), &languages, &|| true);
        let echo = echo.unwrap().unwrap().into_inner();
        assert_eq!(echo, "tr-TR,de-DE,en-US 40x30 Some(7)");

        for (mode, answer) in [
            ("page", [&[0], PAGE.as_bytes()].concat()),
            ("blank", vec![1]),
            ("no-engine", vec![2]),
        ] {
            let raw = run_raw(mode, &request(HEADER, &png(8, 8)));
            assert_eq!(raw.stdout, answer, "{mode}");
            assert!(raw.status.success() && raw.stderr.is_empty(), "{mode}");
        }
    }

    fn child_refuses() {
        let whole = png(64, 64);
        let half = &whole[..whole.len() / 2];
        let padded =
            |length: usize| [HEADER, " ".repeat(length - HEADER.len()).as_bytes()].concat();
        let mut oversized = whole.clone();
        oversized.resize(PICTURE_MAX + 1, 0);
        for (case, input) in [
            ("empty input", Vec::new()),
            ("half a length", vec![24, 0]),
            ("half a header", request(HEADER, &[])[..20].to_vec()),
            ("bad JSON", request(b"{\"app\":", &whole)),
            ("long header", request(&padded(HEADER_MAX + 1), &whole)),
            ("no picture", request(HEADER, &[])),
            ("half a picture", request(HEADER, half)),
            ("no PNG", request(HEADER, b"GIF89a")),
            ("101 MP", request(HEADER, &png_that_claims(10_100, 10_000))),
            ("over 256 MB", request(HEADER, &oversized)),
        ] {
            let answer = run_raw("page", &input);
            assert_eq!(answer.stdout, [3], "{case}");
            assert!(answer.status.success(), "{case}");
            assert!(answer.stderr.is_empty(), "{case}");
        }
        let longest = run_raw("page", &request(&padded(HEADER_MAX), &whole));
        assert_eq!(longest.stdout[0], 0);
    }

    fn parent_errors() {
        let missing = || ChildReader::with_command(PathBuf::from("/nonexistent/reader"), vec![]);
        assert_eq!(read_with(&missing(), &png(8, 8)), Err(PictureFailed::Start));
        for mode in [
            "exit-1",
            "silent",
            "unknown-status",
            "empty-with-text",
            "text-without-text",
            "broken-utf8",
            "too-long",
            "panic",
        ] {
            assert_eq!(read(mode), Err(PictureFailed::Failed), "{mode}");
        }
        let killed = ["-c", "kill -9 $$"].map(OsString::from).to_vec();
        let killed = ChildReader::with_command(PathBuf::from("/bin/sh"), killed);
        assert_eq!(read_with(&killed, &png(8, 8)), Err(PictureFailed::Failed));
        let longest = read("longest").unwrap().unwrap();
        assert_eq!(longest.len(), OCR_MAX_TEXT_BYTES);
    }

    fn parent_refuses_before_a_start() {
        let missing = ChildReader::with_command(PathBuf::from("/nonexistent/reader"), vec![]);
        let room = HEADER_MAX - br#"{"app":"en","system":[""]}"#.len();
        let mut big = png(8, 8);
        big.resize(PICTURE_MAX, 0);
        for (over, answer) in [(0, PictureFailed::Start), (1, PictureFailed::Failed)] {
            let languages = PictureLanguages {
                app: Locale::En,
                system: vec!["x".repeat(room + over)],
            };
            let read = missing.read(&png(8, 8), &languages, &|| true);
            assert_eq!(read, Err(answer), "header {over}");
            big.resize(PICTURE_MAX + over, 0);
            assert_eq!(read_with(&missing, &big), Err(answer), "picture {over}");
        }
        let read = missing.read(&png(8, 8), &english(), &|| false);
        assert_eq!(read, Err(PictureFailed::Stopped));
    }

    fn parent_stops() {
        let started = Instant::now();
        let stopped = reader("deaf").read(&png(8, 8), &english(), &|| started.elapsed() < SHORT);
        let took = started.elapsed();
        assert_eq!(stopped, Err(PictureFailed::Stopped));
        assert!(took >= SHORT && took <= SHORT + STOPPED_WITHIN, "{took:?}");
        assert_eq!(children(), 0);

        let started = Instant::now();
        let hung = read_with(&reader("deaf").with_limit(|_, _| SHORT), &png(8, 8));
        let took = started.elapsed();
        assert_eq!(hung, Err(PictureFailed::TimedOut));
        assert!(took >= SHORT && took <= SHORT + STOPPED_WITHIN, "{took:?}");
        assert_eq!(children(), 0);
    }

    fn children() -> usize {
        let ps = Command::new("/bin/ps")
            .args(["-axo", "pid=,ppid="])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (own, ps_itself) = (std::process::id(), ps.id());
        let listed = String::from_utf8(ps.wait_with_output().unwrap().stdout).unwrap();
        let is_child = |line: &&str| {
            let ids: Vec<u32> = line.split_whitespace().flat_map(str::parse).collect();
            ids[1] == own && ids[0] != ps_itself
        };
        listed.lines().filter(is_child).count()
    }

    fn threads() -> usize {
        let process = std::process::id().to_string();
        let listed = Command::new("/bin/ps").args(["-M", &process]).output();
        String::from_utf8(listed.unwrap().stdout)
            .unwrap()
            .lines()
            .count()
            - 1
    }

    fn no_zombie() {
        let threads_before = threads();
        let small = png(8, 8);
        for run in 0..RUNS {
            assert_eq!(read("page"), text(PAGE), "{run}");
            assert_eq!(read("exit-1"), Err(PictureFailed::Failed), "{run}");
            let started = Instant::now();
            let go_on = || started.elapsed() < Duration::from_millis(60);
            let stopped = reader("deaf").read(&small, &english(), &go_on);
            assert_eq!(stopped, Err(PictureFailed::Stopped), "{run}");
            let short = reader("deaf").with_limit(|_, _| Duration::from_millis(60));
            assert_eq!(
                read_with(&short, &small),
                Err(PictureFailed::TimedOut),
                "{run}"
            );
            let missing = ChildReader::with_command(PathBuf::from("/nonexistent"), vec![]);
            assert_eq!(
                read_with(&missing, &small),
                Err(PictureFailed::Start),
                "{run}"
            );
        }
        assert_eq!(children(), 0);
        assert_eq!(threads(), threads_before);
    }

    fn big_picture() {
        let mut picture = png(8, 8);
        picture.resize(BIG, 0);
        let sent = request(HEADER, &[]).len() + BIG;
        let answer = read_with(&reader("early"), &picture).unwrap().unwrap();
        assert_eq!(answer.len(), 1024 * 1024 + format!(" {sent}").len());
        assert!(answer.ends_with(&format!(" {sent}")));
        let unread = reader("deaf").with_limit(|_, _| SHORT);
        assert_eq!(read_with(&unread, &picture), Err(PictureFailed::TimedOut));
    }

    fn orphan() {
        let started = Instant::now();
        let hung = run_raw("hang", &request(HEADER, &png(8, 8)));
        let took = started.elapsed();
        assert!(!hung.status.success() && hung.stdout.is_empty());
        assert!(took >= SHORT && took < Duration::from_secs(5), "{took:?}");
    }

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl Write for Log {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            let mut log = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            log.extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn nothing_visible() {
        let folder = TempDir::new().unwrap();
        let seen = Command::new(this_program())
            .args(arguments("look-from-a-parent"))
            .env("TMPDIR", folder.path())
            .stderr(Stdio::inherit())
            .output()
            .unwrap();
        let seen = String::from_utf8(seen.stdout).unwrap();
        assert!(seen.contains(r#""child", "look""#), "{seen}");
        assert!(seen.ends_with("[]"), "{seen}");
        assert!(!seen.contains(SENTINEL), "{seen}");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);

        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            assert_eq!(read("sentinel"), text(SENTINEL));
            assert_eq!(read("sentinel-broken"), Err(PictureFailed::Failed));
            let missing = PathBuf::from(format!("/nonexistent/{SENTINEL}"));
            let missing = ChildReader::with_command(missing, vec![SENTINEL.into()]);
            assert_eq!(read_with(&missing, &png(8, 8)), Err(PictureFailed::Start));
        });
        let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        assert!(log.contains("picture_child_not_started"), "{log}");
        assert!(log.contains("picture_child_failed"), "{log}");
        assert!(!log.contains(SENTINEL), "{log}");
    }

    const TESTS: [(&str, fn()); 9] = [
        ("ocr_child::child_reads", child_reads),
        ("ocr_child::child_refuses", child_refuses),
        ("ocr_child::parent_errors", parent_errors),
        (
            "ocr_child::parent_refuses_before_a_start",
            parent_refuses_before_a_start,
        ),
        ("ocr_child::parent_stops", parent_stops),
        ("ocr_child::no_zombie", no_zombie),
        ("ocr_child::big_picture", big_picture),
        ("ocr_child::orphan", orphan),
        ("ocr_child::nothing_visible", nothing_visible),
    ];

    pub fn main() -> ExitCode {
        let arguments: Vec<String> = env::args().skip(1).collect();
        if let [first, mode] = &arguments[..]
            && first == CHILD
        {
            return act(mode);
        }
        let filters: Vec<_> = arguments.iter().filter(|a| !a.starts_with('-')).collect();
        let is_asked = |name: &str| filters.is_empty() || filters.iter().any(|f| name.contains(*f));
        let mut failed = 0;
        for (name, test) in TESTS.iter().filter(|(name, _)| is_asked(name)) {
            let passed = catch_unwind(AssertUnwindSafe(test)).is_ok();
            failed += usize::from(!passed);
            println!("test {name} ... {}", if passed { "ok" } else { "FAILED" });
        }
        println!("test result: {failed} failed");
        ExitCode::from(u8::from(failed > 0))
    }
}

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    live::main()
}

#[cfg(not(target_os = "macos"))]
fn main() {}
