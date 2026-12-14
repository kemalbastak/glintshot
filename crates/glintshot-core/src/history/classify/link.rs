use crate::history::limits::TITLE_MAX_CHARS;

const ENTITY_MAX_BYTES: usize = 10;

pub(super) fn is_link(text: &str) -> bool {
    let text = text.trim();
    let Some((scheme, rest)) = text.split_once(':') else {
        return false;
    };
    let has_target = if scheme.eq_ignore_ascii_case("mailto") {
        is_address_list(rest)
    } else {
        ["http", "https", "ftp"]
            .iter()
            .any(|known| scheme.eq_ignore_ascii_case(known))
            && rest.strip_prefix("//").is_some_and(has_host)
    };
    has_target && !text.contains(|c: char| c.is_whitespace() || c.is_control())
}

fn is_address_list(rest: &str) -> bool {
    let addresses = rest.split_once('?').map_or(rest, |(list, _)| list);
    addresses.split(',').all(|address| {
        address
            .rsplit_once('@')
            .is_some_and(|(user, host)| !user.is_empty() && is_host_name(host))
    })
}

fn has_host(rest: &str) -> bool {
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_and_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if let Some(bracketed) = host_and_port.strip_prefix('[') {
        return bracketed.split_once(']').is_some_and(|(address, port)| {
            is_bracketed_address(address)
                && (port.is_empty() || port.strip_prefix(':').is_some_and(is_port))
        });
    }
    match host_and_port.split_once(':') {
        Some((host, port)) => is_host_name(host) && is_port(port),
        None => is_host_name(host_and_port),
    }
}

fn is_bracketed_address(address: &str) -> bool {
    address.contains(':')
        && address.contains(|c: char| c.is_ascii_hexdigit())
        && address
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
}

fn is_port(port: &str) -> bool {
    port.bytes().all(|b| b.is_ascii_digit()) && (port.is_empty() || port.parse::<u16>().is_ok())
}

fn is_host_name(host: &str) -> bool {
    host.starts_with(char::is_alphanumeric)
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '.' | '_'))
}

pub(super) fn title(html: &[u8]) -> Option<String> {
    let html = String::from_utf8_lossy(html);
    let mut pieces = Pieces { rest: &html };
    pieces.find(|piece| piece.is_tag("a"))?;
    let mut text = String::new();
    for piece in pieces.take_while(|piece| !piece.is_tag("/a")) {
        if let Piece::Text(part) = piece {
            push_decoded(&mut text, part);
        }
    }
    let title: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(TITLE_MAX_CHARS)
        .collect();
    let title = title.trim();
    (!title.is_empty()).then(|| title.to_owned())
}

enum Piece<'a> {
    Text(&'a str),
    Tag(&'a str),
}

impl Piece<'_> {
    fn is_tag(&self, name: &str) -> bool {
        match self {
            Self::Text(_) => false,
            Self::Tag(tag) => tag
                .split(|c: char| c.is_ascii_whitespace())
                .next()
                .is_some_and(|found| found.eq_ignore_ascii_case(name)),
        }
    }
}

struct Pieces<'a> {
    rest: &'a str,
}

impl<'a> Iterator for Pieces<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let Some(markup) = self.rest.strip_prefix('<') else {
            let end = self.rest.find('<').unwrap_or(self.rest.len());
            let (text, rest) = self.rest.split_at(end);
            self.rest = rest;
            return (!text.is_empty()).then_some(Piece::Text(text));
        };
        let (tag, rest) = if markup.starts_with("!--") {
            markup.split_once("-->")?
        } else {
            let end = tag_end(markup)?;
            (&markup[..end], &markup[end + 1..])
        };
        self.rest = rest;
        Some(Piece::Tag(tag))
    }
}

fn tag_end(markup: &str) -> Option<usize> {
    let mut quote = None;
    markup.bytes().position(|byte| {
        match quote {
            Some(open) if open == byte => quote = None,
            Some(_) => {}
            None if matches!(byte, b'"' | b'\'') => quote = Some(byte),
            None => return byte == b'>',
        }
        false
    })
}

fn push_decoded(out: &mut String, text: &str) {
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let entity = &rest[start + 1..];
        let end = entity
            .bytes()
            .take(ENTITY_MAX_BYTES)
            .position(|byte| byte == b';');
        match end.and_then(|end| Some((decode_entity(&entity[..end])?, end))) {
            Some((decoded, end)) => {
                out.push(decoded);
                rest = &entity[end + 1..];
            }
            None => {
                out.push('&');
                rest = entity;
            }
        }
    }
    out.push_str(rest);
}

fn decode_entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => number.parse(),
        };
        return code.ok().and_then(char::from_u32);
    }
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => None,
    }
}
