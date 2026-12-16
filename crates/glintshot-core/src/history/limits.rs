use super::ItemId;

pub use crate::image_probe::MAX_IMAGE_PIXELS;

pub const TEXT_MAX_BYTES: usize = 1_048_576;
pub const ALTERNATE_MAX_BYTES: usize = 262_144;
pub const IMAGE_MAX_LEN: usize = 536_870_912;
pub const IMAGE_BUDGET_BYTES: u64 = 2_147_483_648;
pub const PREVIEW_MAX_CHARS: usize = 1_000;
pub const ITEM_PREVIEW_MAX_CHARS: usize = 20_000;
pub const PICTURE_TEXT_MAX_BYTES: usize = 262_144;
pub const TITLE_MAX_CHARS: usize = 200;
pub const MAX_ITEMS: u32 = 5_000;
pub const MAX_FILES_PER_ITEM: usize = 1_000;
pub const THUMB_MAX_EDGE: u32 = 560;
pub const MAX_SECTIONS: usize = 20;
pub const MAX_QUEUED: usize = 100;
pub const SECTION_NAME_MAX_CHARS: usize = 40;

pub fn plan_image_room(
    total: u64,
    incoming: u64,
    budget: u64,
    removable_oldest_first: &[(ItemId, u64)],
) -> Option<Vec<ItemId>> {
    if incoming > budget {
        return None;
    }
    let needed = total.saturating_add(incoming).saturating_sub(budget);
    let mut freed = 0_u64;
    let mut evicted = Vec::new();
    for (id, bytes) in removable_oldest_first {
        if freed >= needed {
            break;
        }
        freed = freed.saturating_add(*bytes);
        evicted.push(*id);
    }
    (freed >= needed).then_some(evicted)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_048_576;
    const IMAGES: [(ItemId, u64); 3] = [
        (ItemId(7), 60 * MB),
        (ItemId(3), 60 * MB),
        (ItemId(9), 60 * MB),
    ];

    #[test]
    fn room_plan() {
        let budget = IMAGE_BUDGET_BYTES;
        let used = 1_900 * MB;
        for (total, incoming, images, expected) in [
            (used, 200 * MB, &IMAGES[..], Some(vec![ItemId(7)])),
            (
                used,
                209 * MB,
                &IMAGES[..],
                Some(vec![ItemId(7), ItemId(3)]),
            ),
            (used, 208 * MB, &IMAGES[..], Some(vec![ItemId(7)])),
            (used, budget - used, &IMAGES[..], Some(vec![])),
            (budget, 1, &[], None),
            (used, 329 * MB, &IMAGES[..], None),
            (0, budget + 1, &IMAGES[..], None),
            (u64::MAX, 1, &IMAGES[..], None),
        ] {
            assert_eq!(
                plan_image_room(total, incoming, budget, images),
                expected,
                "total {total}, incoming {incoming}"
            );
        }
    }
}
