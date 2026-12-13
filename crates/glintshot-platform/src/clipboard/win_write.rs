use std::borrow::Cow;

use glintshot_core::clipboard::{ChangeToken, ClipboardError, ClipboardWrite};
use glintshot_core::errors::PlatformError;
use glintshot_core::image_ops::decode_png;
use glintshot_core::retry::retry_busy;

use super::dib::dib_v5;
use super::{EntryType, writable_entries};

pub(crate) const DIB_V5_FORMAT: u32 = 17;
pub(crate) const UNICODE_TEXT_FORMAT: u32 = 13;
pub(crate) const OPEN_RETRY_MS: [u64; 4] = [10, 20, 40, 80];

pub(crate) trait ClipboardApi {
    type Block: Copy;

    fn allocate(&self, bytes: &[u8]) -> Result<Self::Block, PlatformError>;
    fn free(&self, block: Self::Block);
    fn open(&self) -> Result<(), ClipboardError>;
    fn empty(&self) -> Result<(), PlatformError>;
    fn set(&self, format: u32, block: Self::Block) -> Result<(), PlatformError>;
    fn change_count(&self) -> u32;
    fn close(&self);
}

pub(crate) type Item<'a> = (u32, Cow<'a, [u8]>);

pub(crate) fn clipboard_items<'a>(
    data: &ClipboardWrite<'a>,
    png_format: u32,
) -> Result<Vec<Item<'a>>, ClipboardError> {
    let entries = writable_entries(data)?;
    let of_kind = |wanted| {
        entries
            .iter()
            .find_map(|(kind, bytes)| (*kind == wanted).then_some(*bytes))
    };
    let mut items = Vec::new();
    if let Some(text) = of_kind(EntryType::Text) {
        items.push((UNICODE_TEXT_FORMAT, Cow::Owned(unicode_text(text)?)));
    }
    if let Some(png) = of_kind(EntryType::Png) {
        let (rgba, width, height) = decode_png(png).map_err(|_| ClipboardError::WriteRejected)?;
        items.push((png_format, Cow::Borrowed(png)));
        items.push((DIB_V5_FORMAT, Cow::Owned(dib_v5(&rgba, width, height)?)));
    }
    if items.is_empty() {
        return Err(ClipboardError::NotImplemented {
            operation: "clipboard_write_format",
            milestone: "v0.4",
        });
    }
    Ok(items)
}

fn unicode_text(text: &[u8]) -> Result<Vec<u8>, ClipboardError> {
    let text = std::str::from_utf8(text).map_err(|_| ClipboardError::WriteRejected)?;
    let lines = text.replace("\r\n", "\n").replace('\n', "\r\n");
    Ok(lines
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect())
}

pub(crate) fn change_token(count: u32) -> Result<ChangeToken, ClipboardError> {
    if count == 0 {
        return Err(ClipboardError::Unavailable);
    }
    Ok(ChangeToken(i64::from(count)))
}

struct OwnedBlock<'a, A: ClipboardApi> {
    api: &'a A,
    format: u32,
    block: Option<A::Block>,
}

impl<'a, A: ClipboardApi> OwnedBlock<'a, A> {
    fn new(api: &'a A, (format, bytes): Item<'_>) -> Result<Self, PlatformError> {
        let block = Some(api.allocate(&bytes)?);
        Ok(Self { api, format, block })
    }

    fn hand_over(&mut self) -> Result<(), PlatformError> {
        if let Some(block) = self.block {
            self.api.set(self.format, block)?;
            self.block = None;
        }
        Ok(())
    }
}

impl<A: ClipboardApi> Drop for OwnedBlock<'_, A> {
    fn drop(&mut self) {
        if let Some(block) = self.block {
            self.api.free(block);
        }
    }
}

struct OpenedClipboard<'a, A: ClipboardApi>(&'a A);

impl<A: ClipboardApi> Drop for OpenedClipboard<'_, A> {
    fn drop(&mut self) {
        self.0.close();
    }
}

pub(crate) fn write_items<A: ClipboardApi>(
    api: &A,
    sleep: &dyn Fn(u64),
    items: Vec<Item<'_>>,
) -> Result<ChangeToken, ClipboardError> {
    let mut blocks = items
        .into_iter()
        .map(|item| OwnedBlock::new(api, item))
        .collect::<Result<Vec<_>, _>>()?;
    retry_busy(sleep, &OPEN_RETRY_MS, || api.open())?;
    let _opened = OpenedClipboard(api);
    api.empty()?;
    for block in &mut blocks {
        block.hand_over()?;
    }
    Ok(ChangeToken(i64::from(api.change_count())))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use glintshot_core::clipboard::{ClipboardFormat, PrivacyMarkers};
    use glintshot_core::image_ops::{PngSpeed, encode_png};

    use super::super::dib::dib_v5;
    use super::*;

    const PNG_FORMAT: u32 = 49_999;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Call {
        Allocate(usize),
        Free(usize),
        Open,
        Empty,
        Set(u32, usize),
        Close,
    }
    use Call::*;

    #[derive(Default)]
    struct FakeClipboard {
        calls: RefCell<Vec<Call>>,
        blocks: Cell<usize>,
        busy_opens: Cell<usize>,
        fail_allocation: Option<usize>,
        fail_empty: bool,
        fail_set: Option<u32>,
        panic_in_set: bool,
    }

    fn refused(operation: &'static str) -> PlatformError {
        PlatformError::Os { operation, code: 5 }
    }

    impl FakeClipboard {
        fn record(&self, call: Call) {
            self.calls.borrow_mut().push(call);
        }

        fn calls(&self) -> Vec<Call> {
            self.calls.borrow().clone()
        }
    }

    impl ClipboardApi for FakeClipboard {
        type Block = usize;

        fn allocate(&self, bytes: &[u8]) -> Result<usize, PlatformError> {
            let block = self.blocks.get() + 1;
            if self.fail_allocation == Some(block) {
                return Err(refused("global_alloc"));
            }
            assert!(!bytes.is_empty());
            self.blocks.set(block);
            self.record(Allocate(block));
            Ok(block)
        }

        fn free(&self, block: usize) {
            self.record(Free(block));
        }

        fn open(&self) -> Result<(), ClipboardError> {
            if self.busy_opens.get() > 0 {
                self.busy_opens.set(self.busy_opens.get() - 1);
                return Err(ClipboardError::Busy);
            }
            self.record(Open);
            Ok(())
        }

        fn empty(&self) -> Result<(), PlatformError> {
            self.record(Empty);
            if self.fail_empty {
                return Err(refused("empty_clipboard"));
            }
            Ok(())
        }

        fn set(&self, format: u32, block: usize) -> Result<(), PlatformError> {
            assert!(!self.panic_in_set, "set panicked");
            if self.fail_set == Some(format) {
                return Err(refused("set_clipboard_data"));
            }
            self.record(Set(format, block));
            Ok(())
        }

        fn change_count(&self) -> u32 {
            let open = !self.calls.borrow().contains(&Close);
            if open { 77 } else { 78 }
        }

        fn close(&self) {
            self.record(Close);
        }
    }

    fn two_items() -> Vec<Item<'static>> {
        vec![
            (PNG_FORMAT, Cow::Borrowed(&[1, 2])),
            (DIB_V5_FORMAT, Cow::Owned(vec![3])),
        ]
    }

    fn write(api: &FakeClipboard) -> (Result<ChangeToken, ClipboardError>, Vec<u64>) {
        let sleeps = RefCell::new(Vec::new());
        let written = write_items(api, &|ms| sleeps.borrow_mut().push(ms), two_items());
        (written, sleeps.into_inner())
    }

    #[test]
    fn a_write_hands_every_block_over_and_closes_the_clipboard() {
        let api = FakeClipboard::default();
        assert_eq!(write(&api), (Ok(ChangeToken(77)), vec![]));
        assert_eq!(
            api.calls(),
            [
                Allocate(1),
                Allocate(2),
                Open,
                Empty,
                Set(PNG_FORMAT, 1),
                Set(DIB_V5_FORMAT, 2),
                Close
            ]
        );
    }

    #[test]
    fn a_clipboard_that_another_app_holds_is_opened_again_and_then_reported_busy() {
        let api = FakeClipboard::default();
        api.busy_opens.set(4);
        assert_eq!(write(&api), (Ok(ChangeToken(77)), vec![10, 20, 40, 80]));

        let api = FakeClipboard::default();
        api.busy_opens.set(5);
        assert_eq!(
            write(&api),
            (Err(ClipboardError::Busy), vec![10, 20, 40, 80])
        );
        assert_eq!(api.busy_opens.get(), 0);
        assert_eq!(api.calls(), [Allocate(1), Allocate(2), Free(1), Free(2)]);
    }

    #[test]
    fn memory_that_the_system_did_not_take_is_freed_once() {
        let api = FakeClipboard {
            fail_allocation: Some(2),
            ..FakeClipboard::default()
        };
        assert_eq!(write(&api).0, Err(refused("global_alloc").into()));
        assert_eq!(api.calls(), [Allocate(1), Free(1)]);

        let api = FakeClipboard {
            fail_empty: true,
            ..FakeClipboard::default()
        };
        assert_eq!(write(&api).0, Err(refused("empty_clipboard").into()));
        assert_eq!(
            api.calls(),
            [
                Allocate(1),
                Allocate(2),
                Open,
                Empty,
                Close,
                Free(1),
                Free(2)
            ]
        );

        let api = FakeClipboard {
            fail_set: Some(DIB_V5_FORMAT),
            ..FakeClipboard::default()
        };
        assert_eq!(write(&api).0, Err(refused("set_clipboard_data").into()));
        assert_eq!(
            api.calls(),
            [
                Allocate(1),
                Allocate(2),
                Open,
                Empty,
                Set(PNG_FORMAT, 1),
                Close,
                Free(2)
            ]
        );
    }

    #[test]
    fn a_panic_closes_the_clipboard_and_frees_the_memory() {
        let api = FakeClipboard {
            panic_in_set: true,
            ..FakeClipboard::default()
        };
        assert!(catch_unwind(AssertUnwindSafe(|| write(&api))).is_err());
        assert_eq!(
            api.calls(),
            [
                Allocate(1),
                Allocate(2),
                Open,
                Empty,
                Close,
                Free(1),
                Free(2)
            ]
        );
    }

    #[test]
    fn a_change_count_of_zero_means_no_access_to_the_clipboard() {
        assert_eq!(change_token(0), Err(ClipboardError::Unavailable));
        assert_eq!(change_token(1), Ok(ChangeToken(1)));
        assert_eq!(change_token(u32::MAX), Ok(ChangeToken(4_294_967_295)));
    }

    fn entries<'a>(entries: Vec<(ClipboardFormat, &'a [u8])>) -> ClipboardWrite<'a> {
        ClipboardWrite {
            entries,
            markers: PrivacyMarkers::default(),
        }
    }

    #[test]
    fn an_image_is_offered_as_its_png_and_then_as_a_dib() {
        let rgba = [1, 2, 3, 255, 4, 5, 6, 100];
        let png = encode_png(&rgba, 2, 1, PngSpeed::Fast).unwrap();
        let data = entries(vec![
            (ClipboardFormat::Tiff, &[9, 9]),
            (ClipboardFormat::Png, &png),
        ]);
        let items = clipboard_items(&data, PNG_FORMAT).unwrap();
        let dib = dib_v5(&rgba, 2, 1).unwrap();
        assert_eq!(
            items,
            [
                (PNG_FORMAT, Cow::Borrowed(png.as_slice())),
                (DIB_V5_FORMAT, Cow::Owned(dib))
            ]
        );
    }

    #[test]
    fn a_write_without_a_readable_png_is_refused() {
        let not_an_image: &[u8] = b"not an image";
        let broken = entries(vec![(ClipboardFormat::Png, not_an_image)]);
        assert_eq!(
            clipboard_items(&broken, PNG_FORMAT),
            Err(ClipboardError::WriteRejected)
        );
        let only_tiff = entries(vec![(ClipboardFormat::Tiff, not_an_image)]);
        assert_eq!(
            clipboard_items(&only_tiff, PNG_FORMAT),
            Err(ClipboardError::NotImplemented {
                operation: "clipboard_write_format",
                milestone: "v0.4"
            })
        );
    }

    #[test]
    fn text_is_offered_as_utf_16_with_windows_line_ends_and_a_closing_zero() {
        let data = entries(vec![(ClipboardFormat::PlainText, "ı\n😀\r\nb".as_bytes())]);
        let units: [u16; 9] = [0x131, 13, 10, 0xd83d, 0xde00, 13, 10, 98, 0];
        let bytes: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        assert_eq!(
            clipboard_items(&data, PNG_FORMAT),
            Ok(vec![(UNICODE_TEXT_FORMAT, Cow::Owned(bytes))])
        );
    }
}
