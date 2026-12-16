use std::borrow::Cow;
use std::ops::{Range, RangeInclusive};

const CARD_DIGITS: RangeInclusive<usize> = 13..=19;
const PRINTED_CARD_GROUPS: [&[usize]; 5] = [
    &[4, 4, 4, 4, 3],
    &[4, 4, 4, 4],
    &[4, 4, 4, 3],
    &[4, 6, 5],
    &[4, 6, 4],
];
const FULLWIDTH_OFFSET: u32 = 0xFEE0;
const PHONE_PREFIX: &[u8] = b"00";
const PHONE_MAX_DIGITS: usize = 15;

const IBAN_LENGTHS: [([u8; 2], usize); 89] = [
    (*b"AD", 24),
    (*b"AE", 23),
    (*b"AL", 28),
    (*b"AT", 20),
    (*b"AZ", 28),
    (*b"BA", 20),
    (*b"BE", 16),
    (*b"BG", 22),
    (*b"BH", 22),
    (*b"BI", 27),
    (*b"BR", 29),
    (*b"BY", 28),
    (*b"CH", 21),
    (*b"CR", 22),
    (*b"CY", 28),
    (*b"CZ", 24),
    (*b"DE", 22),
    (*b"DJ", 27),
    (*b"DK", 18),
    (*b"DO", 28),
    (*b"EE", 20),
    (*b"EG", 29),
    (*b"ES", 24),
    (*b"FI", 18),
    (*b"FK", 18),
    (*b"FO", 18),
    (*b"FR", 27),
    (*b"GB", 22),
    (*b"GE", 22),
    (*b"GI", 23),
    (*b"GL", 18),
    (*b"GR", 27),
    (*b"GT", 28),
    (*b"HN", 28),
    (*b"HR", 21),
    (*b"HU", 28),
    (*b"IE", 22),
    (*b"IL", 23),
    (*b"IQ", 23),
    (*b"IS", 26),
    (*b"IT", 27),
    (*b"JO", 30),
    (*b"KW", 30),
    (*b"KZ", 20),
    (*b"LB", 28),
    (*b"LC", 32),
    (*b"LI", 21),
    (*b"LT", 20),
    (*b"LU", 20),
    (*b"LV", 21),
    (*b"LY", 25),
    (*b"MC", 27),
    (*b"MD", 24),
    (*b"ME", 22),
    (*b"MK", 19),
    (*b"MN", 20),
    (*b"MR", 27),
    (*b"MT", 31),
    (*b"MU", 30),
    (*b"NI", 28),
    (*b"NL", 18),
    (*b"NO", 15),
    (*b"OM", 23),
    (*b"PK", 24),
    (*b"PL", 28),
    (*b"PS", 29),
    (*b"PT", 25),
    (*b"QA", 29),
    (*b"RO", 24),
    (*b"RS", 22),
    (*b"RU", 33),
    (*b"SA", 24),
    (*b"SC", 31),
    (*b"SD", 18),
    (*b"SE", 24),
    (*b"SI", 19),
    (*b"SK", 24),
    (*b"SM", 27),
    (*b"SO", 23),
    (*b"ST", 25),
    (*b"SV", 28),
    (*b"TL", 23),
    (*b"TN", 24),
    (*b"TR", 26),
    (*b"UA", 29),
    (*b"VA", 22),
    (*b"VG", 24),
    (*b"XK", 20),
    (*b"YE", 30),
];

pub(super) fn plain(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    let mut plain = String::with_capacity(text.len());
    each_plain_char(text, |_, c| plain.push(c));
    Cow::Owned(plain)
}

pub(super) fn places_in_source<K>(
    text: &str,
    in_plain: Vec<(K, Range<usize>)>,
) -> Vec<(K, Range<usize>)> {
    if in_plain.is_empty() || text.is_ascii() {
        return in_plain;
    }
    let mut sources: Vec<Range<usize>> = Vec::with_capacity(text.len());
    each_plain_char(text, |source, c| {
        sources.extend(std::iter::repeat_n(source, c.len_utf8()));
    });
    in_plain
        .into_iter()
        .map(|(kind, place)| {
            let last = place.end - 1;
            (kind, sources[place.start].start..sources[last].end)
        })
        .collect()
}

fn each_plain_char(text: &str, mut push: impl FnMut(Range<usize>, char)) {
    let mut after_invisible = false;
    let mut last = None;
    for (at, source) in text.char_indices() {
        if is_invisible(source) {
            after_invisible = true;
            continue;
        }
        let place = at..at + source.len_utf8();
        let c = plain_char(source);
        let splits_word = after_invisible
            && c.is_ascii_alphanumeric()
            && last.is_some_and(|last: char| last.is_ascii_alphanumeric());
        if splits_word {
            push(place.clone(), ' ');
        }
        push(place, c);
        last = Some(c);
        after_invisible = false;
    }
}

pub(super) fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}'
            | '\u{feff}'
    )
}

fn plain_char(c: char) -> char {
    match c {
        '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}' => {
            ' '
        }
        '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{fe58}' | '\u{fe63}' => '-',
        '\u{ff01}'..='\u{ff5e}' => fullwidth_to_ascii(c),
        _ => c,
    }
}

fn fullwidth_to_ascii(c: char) -> char {
    char::from_u32(u32::from(c) - FULLWIDTH_OFFSET).unwrap_or(c)
}

pub(super) fn cards(text: &str) -> impl Iterator<Item = &str> {
    let bytes = text.as_bytes();
    digit_runs(bytes)
        .flat_map(|groups| cards_in(bytes, &groups))
        .map(|found| &text[found])
}

pub(super) fn ibans(text: &str) -> impl Iterator<Item = &str> {
    (0..text.len()).filter_map(|at| iban_end(text.as_bytes(), at).map(|end| &text[at..end]))
}

fn digit_runs(bytes: &[u8]) -> impl Iterator<Item = Vec<Range<usize>>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < bytes.len() {
            if let Some(end) = iban_end(bytes, at) {
                at = end;
            } else if bytes[at].is_ascii_digit() {
                let groups = digit_groups(bytes, at);
                at = groups.last().map_or(at + 1, |group| group.end);
                return Some(groups);
            } else {
                at += 1;
            }
        }
        None
    })
}

fn separator_len(bytes: &[u8]) -> usize {
    usize::from(matches!(bytes, [b' ' | b'-', ..]))
}

fn digit_groups(bytes: &[u8], start: usize) -> Vec<Range<usize>> {
    let mut groups = Vec::new();
    let mut at = start;
    loop {
        let digits = bytes[at..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let end = at + digits;
        if digits == 0 {
            return groups;
        }
        groups.push(at..end);
        match separator_len(&bytes[end..]) {
            0 => return groups,
            separator => at = end + separator,
        }
    }
}

fn cards_in(bytes: &[u8], groups: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut found: Vec<_> = (0..groups.len())
        .flat_map(|first| {
            let rest = &groups[first..];
            let single = rest
                .get(..1)
                .filter(|one| CARD_DIGITS.contains(&one[0].len()));
            let shaped = PRINTED_CARD_GROUPS.iter().filter_map(|shape| {
                rest.get(..shape.len())
                    .filter(|window| window.iter().map(Range::len).eq(shape.iter().copied()))
            });
            single.into_iter().chain(shaped)
        })
        .filter_map(|window| card_number(bytes, window))
        .collect();
    if CARD_DIGITS.contains(&digit_count(groups)) && !follows_plus(bytes, groups) {
        let whole = card_number(bytes, groups).filter(|whole| !found.contains(whole));
        found.extend(whole);
    }
    found
}

fn card_number(bytes: &[u8], groups: &[Range<usize>]) -> Option<Range<usize>> {
    let span = groups.first()?.start..groups.last()?.end;
    let is_phone = bytes[span.clone()].starts_with(PHONE_PREFIX)
        || (follows_plus(bytes, groups) && digit_count(groups) <= PHONE_MAX_DIGITS);
    (!is_phone && has_luhn_digit(&bytes[span.clone()])).then_some(span)
}

fn digit_count(groups: &[Range<usize>]) -> usize {
    groups.iter().map(Range::len).sum()
}

fn follows_plus(bytes: &[u8], groups: &[Range<usize>]) -> bool {
    groups
        .first()
        .is_some_and(|group| bytes[..group.start].ends_with(b"+"))
}

fn has_luhn_digit(number: &[u8]) -> bool {
    let sum: u32 = number
        .iter()
        .rev()
        .filter(|byte| byte.is_ascii_digit())
        .enumerate()
        .map(|(place, byte)| {
            let digit = u32::from(byte - b'0');
            match (place % 2, digit) {
                (0, _) => digit,
                (_, 0..=4) => digit * 2,
                _ => digit * 2 - 9,
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

fn iban_end(bytes: &[u8], start: usize) -> Option<usize> {
    let country = [
        bytes.get(start)?.to_ascii_uppercase(),
        bytes.get(start + 1)?.to_ascii_uppercase(),
    ];
    if !country.iter().all(u8::is_ascii_uppercase) || !super::starts_word(bytes, start) {
        return None;
    }
    let check_digits = start + 2 + separator_len(&bytes[start + 2..]);
    if !bytes
        .get(check_digits..check_digits + 2)?
        .iter()
        .all(u8::is_ascii_digit)
    {
        return None;
    }
    let row = IBAN_LENGTHS
        .binary_search_by_key(&country, |(known, _)| *known)
        .ok()?;
    let length = IBAN_LENGTHS[row].1;
    let mut characters = Vec::with_capacity(length);
    let mut at = start;
    while characters.len() < length {
        if !bytes.get(at)?.is_ascii_alphanumeric() {
            at += separator_len(&bytes[at..]);
        }
        characters.push(*bytes.get(at).filter(|byte| byte.is_ascii_alphanumeric())?);
        at += 1;
    }
    let ends = !bytes.get(at).is_some_and(u8::is_ascii_alphanumeric);
    (ends && remainder_97(&characters) == Some(1)).then_some(at)
}

fn remainder_97(characters: &[u8]) -> Option<u32> {
    let (head, body) = characters.split_at_checked(4)?;
    body.iter().chain(head).try_fold(0, |remainder, byte| {
        let value = char::from(*byte).to_digit(36)?;
        let shift = if value < 10 { 10 } else { 100 };
        Some((remainder * shift + value) % 97)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iban_countries_are_sorted_for_the_search() {
        assert!(IBAN_LENGTHS.is_sorted_by(|a, b| a.0 < b.0));
    }
}
