use std::{path::Path, sync::LazyLock};

pub(super) const MODES: &[(&str, &str)] = &[
    ("", "Авто"),
    ("plain", "Текст"),
    ("yaml", "YAML"),
    ("xml", "XML"),
    ("json", "JSON"),
    ("toml", "TOML"),
    ("ini", "INI"),
    ("html", "HTML"),
    ("css", "CSS"),
    ("js", "JavaScript"),
    ("ts", "TypeScript"),
    ("tsx", "TSX"),
    ("py", "Python"),
    ("rs", "Rust"),
    ("go", "Go"),
    ("java", "Java"),
    ("c", "C"),
    ("cpp", "C++"),
    ("cs", "C#"),
    ("php", "PHP"),
    ("rb", "Ruby"),
    ("sql", "SQL"),
    ("sh", "Bash"),
    ("ps1", "PowerShell"),
    ("md", "Markdown"),
    ("dockerfile", "Dockerfile"),
];

pub(super) fn detect(text: &str) -> &'static str {
    // Keep the work per edit bounded, including for single-line documents.
    let sample = text[..text.floor_char_boundary(8192)]
        .trim_start_matches('\u{feff}')
        .trim_start();
    if sample.is_empty() {
        return "plain";
    }
    if sample.starts_with("<?php") {
        return "php";
    }
    if sample.starts_with('<') {
        let tag = sample
            .split([' ', '>', '\n', '\t', '\r'])
            .next()
            .unwrap_or_default();
        return match tag.to_ascii_lowercase().as_str() {
            "<!doctype" if sample.to_ascii_lowercase().starts_with("<!doctype html") => "html",
            "<html" | "<div" | "<head" | "<body" | "<script" | "<section" | "<p" => "html",
            _ if sample.starts_with("<?xml") || sample.contains('>') => "xml",
            _ => "plain",
        };
    }
    if sample.starts_with("#!") {
        let first = sample.lines().next().unwrap_or_default();
        for (token, lang) in [
            ("python", "py"),
            ("node", "js"),
            ("ruby", "rb"),
            ("sh", "sh"),
        ] {
            if first.contains(token) {
                return lang;
            }
        }
    }
    if looks_like_yaml(sample) {
        return "yaml";
    }
    static RULES: LazyLock<Vec<(&str, regex::Regex)>> = LazyLock::new(|| {
        [
            ("json", r#"\A(?:\{\s*(?:"|\})|\[\s*(?:[\[\{\]"0-9-]|true|false|null))"#),
            ("rs", r"^(?:pub\s+)?(?:async\s+)?fn\s+\w+|^use\s+\w+::|^impl\s+\w+|^let\s+mut\s"),
            ("py", r#"^(?:async\s+)?def\s+\w+\(|^from\s+\S+\s+import\s|^import\s+[\w.]+\s*$|^print\(|^if __name__\s*=="#),
            ("go", r"^package\s+\w+\s*$|^func\s+\w+\("),
            ("cs", r"^using System[.;]|^Console\.Write"),
            ("java", r"^(?:package|import)\s+[\w.]+;|^public (?:static void main|class )"),
            ("cpp", r"^#include\s*[<\x22]|^std::|^int main\("),
            ("ts", r"^(?:export\s+)?(?:interface\s+\w+|type\s+\w+\s*=)|^(?:const|let)\s+\w+\s*:\s*\w+\s*="),
            ("js", r"^(?:export\s+)?(?:(?:const|let|var)\s+\w+\s*=|(?:async\s+)?function\s+\w+\()|^console\.log\(|^import .+ from "),
            ("sql", r"(?i)^(?:select\s+.+\s+from\b|insert into |create table |delete from |update \S+ set )"),
            ("dockerfile", r"^FROM\s+\S+"),
            ("ps1", r"(?i)^(?:Write-Host|Get-ChildItem|Set-Location|Get-Process)\b"),
            ("css", r"^[.#]?[\w-]+\s*\{\s*[\w-]+\s*:"),
            ("toml", r"^\[[\w.-]+\]\s*\n\s*[\w.-]+\s*="),
        ].into_iter().map(|(lang, pattern)| (lang, regex::Regex::new(&format!("(?m){pattern}")).unwrap())).collect()
    });
    for (lang, rule) in RULES.iter() {
        if rule.is_match(sample) {
            return lang;
        }
    }
    "plain"
}

fn looks_like_yaml(sample: &str) -> bool {
    static KEY: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"^(?:-\s+)?(?:[\w.-]+|"[^"]+"|'[^']+'):(?:\s|$)"#).unwrap()
    });
    let mut lines = sample
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'));
    if let Some(first) = lines.next() {
        if first == "---" || first.starts_with("%YAML ") {
            return true;
        }
        if KEY.is_match(first) {
            return first.ends_with(':') || lines.any(|s| KEY.is_match(s) || s.starts_with("- "));
        }
        if first.starts_with("- ") && lines.next().is_some_and(|s| s.starts_with("- ")) {
            return true;
        }
    }
    false
}

pub(super) fn automatic(path: Option<&Path>, text: &str) -> String {
    if path.is_none() {
        return detect(text).into();
    }
    language(path)
}

pub(super) fn language(path: Option<&Path>) -> String {
    let Some(name) = path.and_then(Path::file_name).and_then(|s| s.to_str()) else {
        return "plain".into();
    };
    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "makefile" | "gnumakefile" => return "makefile".into(),
        "dockerfile" | "containerfile" => return "dockerfile".into(),
        "cmakelists.txt" => return "cmake".into(),
        ".bashrc" | ".bash_profile" | ".profile" | ".zshrc" => return "sh".into(),
        _ => {}
    }

    // Syntect accepts extensions directly and leaves unknown tokens unstyled.
    let ext = Path::new(&name).extension().and_then(|s| s.to_str());
    match ext {
        None | Some("" | "txt" | "log") => "plain",
        Some("yml") => "yaml",
        Some("xsd" | "xsl" | "xslt" | "svg" | "csproj" | "xaml") => "xml",
        Some("mjs" | "cjs") => "js",
        Some("mts" | "cts") => "ts",
        Some("pyw") => "py",
        Some("psm1" | "psd1") => "ps1",
        Some(other) => other,
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_pasted_code_in_untitled_tabs() {
        for (text, expected) in [
            (
                "services:\n  nginx:\n    image: nginx:alpine\n    ports:\n      - \"80:80\"",
                "yaml",
            ),
            ("# settings\nhost: localhost\nport: 80", "yaml"),
            ("---\n- first\n- second", "yaml"),
            ("\u{feff}<?xml version=\"1.0\"?><root/>", "xml"),
            ("<project><name>Test</name></project>", "xml"),
            ("<!DOCTYPE html><html></html>", "html"),
            ("{\"key\": true}", "json"),
            ("fn main() {}", "rs"),
            ("def main():\n    print(42)", "py"),
            ("const x = 1;", "js"),
            ("const x: number = 1;", "ts"),
            ("SELECT * FROM users", "sql"),
            ("Заметка: купить хлеб", "plain"),
            ("", "plain"),
        ] {
            assert_eq!(automatic(None, text), expected, "{text}");
        }
        assert_eq!(automatic(Some(Path::new("notes.txt")), "<root/>"), "plain");
        assert_eq!(automatic(Some(Path::new("config.YML")), ""), "yaml");
        assert_eq!(automatic(Some(Path::new("config.yaml")), ""), "yaml");
        assert_eq!(automatic(Some(Path::new("config.XML")), ""), "xml");
    }

    #[test]
    fn selects_syntax_by_filename_or_last_extension() {
        assert_eq!(language(None), "plain");
        for (name, expected) in [
            ("src/main.RS", "rs"),
            ("пример.py", "py"),
            ("app.test.tsx", "tsx"),
            ("dev.mjs", "js"),
            ("types.d.cts", "ts"),
            ("CMakeLists.txt", "cmake"),
            ("Makefile", "makefile"),
            (".bashrc", "sh"),
            ("notes.rs.txt", "plain"),
            ("README", "plain"),
        ] {
            assert_eq!(language(Some(Path::new(name))), expected, "{name}");
        }
    }
}
