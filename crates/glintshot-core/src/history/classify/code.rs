use crate::history::managers::same_app;

const CODE_APPS: [&str; 12] = [
    "com.apple.Terminal",
    "com.apple.dt.Xcode",
    "com.googlecode.iterm2",
    "com.microsoft.VSCode",
    "com.sublimetext.4",
    "dev.zed.Zed",
    "com.mitchellh.ghostty",
    "net.kovidgoyal.kitty",
    "org.alacritty",
    "Code.exe",
    "WindowsTerminal.exe",
    "devenv.exe",
];
const JETBRAINS_PREFIX: &str = "com.jetbrains.";

const KEYWORDS: [&str; 27] = [
    "#define",
    "#include",
    "async",
    "class",
    "const",
    "def",
    "elif",
    "enum",
    "export",
    "fn",
    "func",
    "function",
    "impl",
    "import",
    "interface",
    "let",
    "namespace",
    "private",
    "protected",
    "pub",
    "public",
    "return",
    "static",
    "struct",
    "type",
    "use",
    "var",
];
const SQL_KEYWORDS: [&str; 5] = ["ALTER", "CREATE", "INSERT", "SELECT", "WHERE"];

#[derive(Default)]
struct Signals {
    braces: bool,
    semicolon_end: bool,
    indent: bool,
    keyword: bool,
}

impl Signals {
    fn add_line(&mut self, line: &str) {
        let code = line.trim();
        if code.is_empty() {
            return;
        }
        self.braces = self.braces || code.contains(['{', '}']);
        self.semicolon_end = self.semicolon_end || code.ends_with(';');
        self.indent = self.indent || line.starts_with('\t') || line.starts_with("  ");
        self.keyword = self.keyword || starts_with_keyword(code);
    }

    fn count(&self) -> usize {
        [self.braces, self.semicolon_end, self.indent, self.keyword]
            .into_iter()
            .filter(|found| *found)
            .count()
    }
}

pub(super) fn is_code(text: &str, app_id: Option<&str>) -> bool {
    let needed = if app_id.is_some_and(is_code_app) {
        1
    } else if text.trim().contains('\n') {
        2
    } else {
        return false;
    };
    let mut signals = Signals::default();
    text.lines().any(|line| {
        signals.add_line(line);
        signals.count() >= needed
    })
}

fn is_code_app(app_id: &str) -> bool {
    app_id.starts_with(JETBRAINS_PREFIX) || CODE_APPS.iter().any(|known| same_app(known, app_id))
}

fn starts_with_keyword(code: &str) -> bool {
    let word = code
        .split(|c: char| !c.is_alphanumeric() && c != '#')
        .next()
        .unwrap_or_default();
    if SQL_KEYWORDS.contains(&word) {
        return true;
    }
    if word == "from" {
        return code.contains(" import ");
    }
    KEYWORDS.contains(&word)
        && (code.contains(['(', '=', '{', '[', '<']) || code.ends_with([':', ';']))
}
