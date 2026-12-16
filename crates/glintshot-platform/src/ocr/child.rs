use std::env;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{self, Child, ChildStdin, ChildStdout, Command, ExitCode, ExitStatus, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use glintshot_core::history::{PictureFailed, PictureLanguages, PictureReader};
use glintshot_core::image_ops::{decode_png, png_size};
use glintshot_core::ocr::{
    ExportedPixels, OCR_MAX_TEXT_BYTES, OCR_MIN_SIDE, OCR_TILE_SIDE, OcrEngine, OcrError, ScanStop,
    read_limit_ms, read_tiles, tile_plan,
};
use glintshot_core::redact::Redacted;

const READ_TEXT: &str = "--read-text";
const HEADER_MAX: usize = 4 * 1024;
const PICTURE_MAX: usize = 256 * 1024 * 1024;
const TIME_AROUND_THE_READ: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(50);

const TEXT: u8 = 0;
const EMPTY: u8 = 1;
const NO_ENGINE: u8 = 2;
const FAILED: u8 = 3;

#[cfg(any(target_os = "windows", test))]
const CHILD_FLAGS: u32 = 0x0800_0000;

pub type PictureLimit = fn(width: u32, height: u32) -> Duration;

fn picture_limit(width: u32, height: u32) -> Duration {
    Duration::from_millis(read_limit_ms(width, height)) + TIME_AROUND_THE_READ
}

pub fn is_child_call(arguments: impl IntoIterator<Item = OsString>) -> bool {
    arguments.into_iter().eq([READ_TEXT])
}

pub fn run_child(engine: &dyn OcrEngine) -> ExitCode {
    run_child_within(engine, picture_limit)
}

pub fn run_child_within(engine: &dyn OcrEngine, limit: PictureLimit) -> ExitCode {
    let answer = match read_input(io::stdin().lock()) {
        Ok((languages, png)) => answer(engine, &languages, png, limit),
        Err(_) => vec![FAILED],
    };
    let mut out = io::stdout().lock();
    match out.write_all(&answer).and_then(|()| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn read_input(mut input: impl Read) -> io::Result<(PictureLanguages, Vec<u8>)> {
    let mut length = [0; size_of::<u32>()];
    input.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > HEADER_MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut header = vec![0; length];
    input.read_exact(&mut header)?;
    let languages = PictureLanguages::from_json(&header).map_err(io::Error::other)?;
    let mut png = Vec::new();
    input.take(PICTURE_MAX as u64 + 1).read_to_end(&mut png)?;
    if png.len() > PICTURE_MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((languages, png))
}

fn answer(
    engine: &dyn OcrEngine,
    languages: &PictureLanguages,
    png: Vec<u8>,
    limit: PictureLimit,
) -> Vec<u8> {
    match read_picture(engine, languages, png, limit) {
        Ok(Some(text)) => [&[TEXT], text.expose().as_bytes()].concat(),
        Ok(None) => vec![EMPTY],
        Err(PictureFailed::NoEngine) => vec![NO_ENGINE],
        Err(_) => vec![FAILED],
    }
}

fn read_picture(
    engine: &dyn OcrEngine,
    languages: &PictureLanguages,
    png: Vec<u8>,
    limit: PictureLimit,
) -> Result<Option<Redacted<String>>, PictureFailed> {
    let (width, height) = png_size(&png).map_err(|_| PictureFailed::Failed)?;
    tile_plan(width, height, OCR_TILE_SIDE).map_err(|_| PictureFailed::Failed)?;
    if width.min(height) < OCR_MIN_SIDE {
        return Ok(None);
    }
    exit_after(limit(width, height)).map_err(|_| PictureFailed::Failed)?;
    let (rgba, width, height) = decode_png(png).map_err(|_| PictureFailed::Failed)?;
    let image = ExportedPixels {
        width,
        height,
        rgba: Arc::new(rgba),
    };
    let (app, system) = (languages.app, &languages.system);
    read_tiles(engine, &image, app, system, &|| true, &|| {})
        .map(|found| found.text)
        .map_err(|stop| match stop {
            ScanStop::Ocr(OcrError::NoEngine | OcrError::LanguageUnavailable) => {
                PictureFailed::NoEngine
            }
            ScanStop::Stopped | ScanStop::Plan(_) | ScanStop::Ocr(_) => PictureFailed::Failed,
        })
}

fn exit_after(limit: Duration) -> io::Result<()> {
    thread::Builder::new()
        .name("glintshot-limit".to_owned())
        .spawn(move || {
            thread::sleep(limit);
            process::exit(1)
        })
        .map(drop)
}

pub struct ChildReader {
    program: PathBuf,
    arguments: Vec<OsString>,
    limit: PictureLimit,
}

impl ChildReader {
    pub fn current() -> Result<Self, PictureFailed> {
        let program = env::current_exe().map_err(not_started)?;
        Ok(Self::with_command(program, vec![READ_TEXT.into()]))
    }

    pub fn with_command(program: PathBuf, arguments: Vec<OsString>) -> Self {
        Self {
            program,
            arguments,
            limit: picture_limit,
        }
    }

    pub fn with_limit(self, limit: PictureLimit) -> Self {
        Self { limit, ..self }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(&self.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(target_os = "windows")]
        std::os::windows::process::CommandExt::creation_flags(&mut command, CHILD_FLAGS);
        command
    }

    fn ask(
        &self,
        head: &[u8],
        png: &[u8],
        limit: Duration,
        go_on: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, PictureFailed> {
        let started = Instant::now();
        let mut child = Running(self.command().spawn().map_err(not_started)?);
        let (Some(stdin), Some(stdout)) = (child.0.stdin.take(), child.0.stdout.take()) else {
            return Err(PictureFailed::Start);
        };
        thread::scope(|scope| {
            // Owned here: an early return ends the child first, then the scope can join both threads.
            let mut child = child;
            let writer = thread::Builder::new()
                .name("glintshot-picture-in".to_owned())
                .spawn_scoped(scope, move || send(stdin, head, png))
                .map_err(not_started)?;
            let reader = thread::Builder::new()
                .name("glintshot-picture-out".to_owned())
                .spawn_scoped(scope, move || receive(stdout))
                .map_err(not_started)?;
            let status = child.wait(started, limit, go_on)?;
            match (writer.join(), reader.join()) {
                (Ok(Ok(())), Ok(Ok(answer))) if status.success() => Ok(answer),
                _ => {
                    tracing::warn!(code = "picture_child_failed", exit = ?status.code());
                    Err(PictureFailed::Failed)
                }
            }
        })
    }
}

impl PictureReader for ChildReader {
    fn read(
        &self,
        png: &[u8],
        languages: &PictureLanguages,
        go_on: &dyn Fn() -> bool,
    ) -> Result<Option<Redacted<String>>, PictureFailed> {
        let header = languages.to_json()?;
        if header.len() > HEADER_MAX || png.len() > PICTURE_MAX {
            return Err(PictureFailed::Failed);
        }
        let (width, height) = png_size(png).map_err(|_| PictureFailed::Failed)?;
        if !go_on() {
            return Err(PictureFailed::Stopped);
        }
        let head = [&(header.len() as u32).to_le_bytes(), &header[..]].concat();
        let answer = self.ask(&head, png, (self.limit)(width, height), go_on)?;
        text_of(&answer)
    }
}

fn not_started(error: io::Error) -> PictureFailed {
    tracing::warn!(code = "picture_child_not_started", error = %error);
    PictureFailed::Start
}

fn send(mut stdin: ChildStdin, head: &[u8], png: &[u8]) -> io::Result<()> {
    stdin.write_all(head)?;
    stdin.write_all(png)
}

fn receive(stdout: ChildStdout) -> io::Result<Vec<u8>> {
    let mut answer = Vec::new();
    let longest = 1 + OCR_MAX_TEXT_BYTES as u64;
    stdout.take(longest + 1).read_to_end(&mut answer)?;
    Ok(answer)
}

fn text_of(answer: &[u8]) -> Result<Option<Redacted<String>>, PictureFailed> {
    match answer {
        [TEXT, text @ ..] if (1..=OCR_MAX_TEXT_BYTES).contains(&text.len()) => {
            let text = str::from_utf8(text).map_err(|_| broken_answer(answer))?;
            Ok(Some(Redacted::new(text.to_owned())))
        }
        [EMPTY] => Ok(None),
        [NO_ENGINE] => Err(PictureFailed::NoEngine),
        [FAILED] => Err(PictureFailed::Failed),
        _ => Err(broken_answer(answer)),
    }
}

fn broken_answer(answer: &[u8]) -> PictureFailed {
    tracing::warn!(code = "picture_child_failed", bytes = answer.len());
    PictureFailed::Failed
}

struct Running(Child);

impl Running {
    fn wait(
        &mut self,
        started: Instant,
        limit: Duration,
        go_on: &dyn Fn() -> bool,
    ) -> Result<ExitStatus, PictureFailed> {
        loop {
            match self.0.try_wait() {
                Ok(Some(status)) => return Ok(status),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(code = "picture_child_failed", error = %error);
                    return Err(PictureFailed::Failed);
                }
            }
            if !go_on() {
                return Err(PictureFailed::Stopped);
            }
            let left = limit.saturating_sub(started.elapsed());
            if left.is_zero() {
                return Err(PictureFailed::TimedOut);
            }
            thread::sleep(left.min(POLL));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Err(error) = self.0.kill().and_then(|()| self.0.wait()) {
            tracing::warn!(code = "picture_child_not_ended", error = %error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_argument_alone_starts_the_child() {
        for (arguments, is_child) in [
            (&["--read-text"][..], true),
            (&[], false),
            (&["--read-text", "--read-text"], false),
            (&["--read-text", ""], false),
            (&["-psn_0_1", "--read-text"], false),
            (&["--read-text=1"], false),
            (&["--READ-TEXT"], false),
        ] {
            let call = arguments.iter().map(OsString::from);
            assert_eq!(is_child_call(call), is_child, "{arguments:?}");
        }
    }

    #[test]
    fn the_limit_is_five_seconds_over_the_limit_of_the_tiles() {
        for ((width, height), seconds) in [((3_024, 1_964), 18), ((1_920, 1_080), 15)] {
            let limit = picture_limit(width, height);
            assert_eq!(limit, Duration::from_secs(seconds), "{width}x{height}");
        }
    }

    #[test]
    fn the_child_has_no_console_window_on_windows() {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const FLAGS_THAT_SWITCH_IT_OFF: u32 = 0x0000_0008 | 0x0000_0010;
        assert_eq!(CHILD_FLAGS & CREATE_NO_WINDOW, CREATE_NO_WINDOW);
        assert_eq!(CHILD_FLAGS & FLAGS_THAT_SWITCH_IT_OFF, 0);
    }
}
