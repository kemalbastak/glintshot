pub(super) fn is_color(text: &str) -> bool {
    let text = text.trim();
    match text.strip_prefix('#') {
        Some(digits) => {
            matches!(digits.len(), 3 | 4 | 6 | 8) && digits.bytes().all(|b| b.is_ascii_hexdigit())
        }
        None => is_color_function(text),
    }
}

fn is_color_function(text: &str) -> bool {
    let Some((name, arguments)) = text.strip_suffix(')').and_then(|call| call.split_once('('))
    else {
        return false;
    };
    let is_hsl = ["hsl", "hsla"]
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known));
    let is_rgb = ["rgb", "rgba"]
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known));
    if !is_hsl && !is_rgb {
        return false;
    }
    let Some(parts) = split_arguments(arguments) else {
        return false;
    };
    parts.iter().enumerate().all(|(index, part)| {
        let part = if is_hsl && index == 0 {
            without_angle_unit(part)
        } else {
            part
        };
        is_number(part.strip_suffix('%').unwrap_or(part))
    })
}

fn split_arguments(arguments: &str) -> Option<Vec<&str>> {
    let parts: Vec<&str> = if arguments.contains(',') {
        arguments.splitn(5, ',').map(str::trim).collect()
    } else if let Some((channels, alpha)) = arguments.split_once('/') {
        let mut parts: Vec<&str> = channels.split_whitespace().take(4).collect();
        if parts.len() != 3 {
            return None;
        }
        parts.push(alpha.trim());
        parts
    } else {
        let parts: Vec<&str> = arguments.split_whitespace().take(4).collect();
        if parts.len() != 3 {
            return None;
        }
        parts
    };
    matches!(parts.len(), 3 | 4).then_some(parts)
}

fn without_angle_unit(part: &str) -> &str {
    ["deg", "grad", "rad", "turn"]
        .iter()
        .find_map(|unit| part.strip_suffix(unit))
        .unwrap_or(part)
}

fn is_number(part: &str) -> bool {
    part.bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+'))
        && part.parse::<f64>().is_ok()
}
