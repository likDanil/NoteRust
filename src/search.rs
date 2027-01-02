use regex::RegexBuilder;
use std::ops::Range;

#[derive(Default)]
pub struct Search {
    pub pattern: bool,
    pub case: bool,
    pub word: bool,
    pub matches: Vec<Range<usize>>,
    pub index: usize,
    pub error: Option<String>,
}

impl Search {
    pub fn refresh(&mut self, text: &str, query: &str, cursor: usize) {
        self.matches.clear();
        self.index = 0;
        self.error = None;
        if query.is_empty() {
            return;
        }
        match self.compile(query) {
            Ok(re) => {
                self.matches.extend(re.find_iter(text).map(|m| m.range()));
                let next = self.matches.partition_point(|m| m.start < cursor);
                if next < self.matches.len() {
                    self.index = next;
                }
            }
            Err(e) => {
                self.error = Some(e.to_string().lines().last().unwrap_or_default().to_owned())
            }
        }
    }

    pub fn compile(&self, query: &str) -> Result<regex::Regex, regex::Error> {
        let mut source = if self.pattern {
            query.to_owned()
        } else {
            regex::escape(query)
        };
        if self.word {
            source = format!(r"\b(?:{source})\b");
        }
        RegexBuilder::new(&source)
            .case_insensitive(!self.case)
            .multi_line(true)
            .build()
    }

    pub fn step(&mut self, back: bool) {
        let n = self.matches.len();
        if n > 0 {
            self.index = if back {
                (self.index + n - 1) % n
            } else {
                (self.index + 1) % n
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_and_case() {
        let mut s = Search::default();
        s.refresh("Я. я! я.", "я.", 0);
        assert_eq!(s.matches, [0..3, 8..11]);
        s.case = true;
        s.refresh("Я. я! я.", "я.", 0);
        assert_eq!(s.matches.len(), 1);
        assert_eq!(s.matches[0], 8..11);
    }

    #[test]
    fn line_anchors_and_wrap() {
        let mut s = Search {
            pattern: true,
            ..Default::default()
        };
        s.refresh("abc\n123\n456", r"^\d+", 7);
        assert_eq!(s.matches, [4..7, 8..11]);
        assert_eq!(s.index, 1);
        s.step(false);
        assert_eq!(s.index, 0);
        s.step(true);
        assert_eq!(s.index, 1);
    }

    #[test]
    fn unicode_whole_words() {
        let mut s = Search {
            word: true,
            ..Default::default()
        };
        let text = "котик Кот, кот_2. кот";
        s.refresh(text, "кот", 0);
        let found: Vec<_> = s.matches.iter().map(|m| &text[m.clone()]).collect();
        assert_eq!(found, ["Кот", "кот"]);
    }

    #[test]
    fn invalid_and_empty_patterns() {
        let mut s = Search {
            pattern: true,
            ..Default::default()
        };
        s.refresh("я", "^", 0);
        assert_eq!(s.matches.len(), 1);
        assert_eq!(s.matches[0], 0..0);
        s.refresh("я", "[", 0);
        assert!(s.error.is_some() && s.matches.is_empty());
        s.step(true);
        s.refresh("я", "", 0);
        assert!(s.error.is_none() && s.matches.is_empty());
    }
}
