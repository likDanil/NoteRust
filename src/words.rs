use super::*;
use gpui_component::input::{RangeDecoration, RangeDecorationCollection, RangeDecorationStyle};
use std::{ops::Range, sync::LazyLock, time::Duration};

#[derive(Default)]
pub(super) struct Highlights {
    marks: Option<RangeDecorationCollection>,
    selection: Option<Range<usize>>,
    pending: Option<Task<()>>,
}

impl Highlights {
    pub fn attach(&mut self, body: &Entity<EditorState>, cx: &mut Context<Editor>) {
        if let Some(old) = self.marks.take() {
            old.dispose(cx);
        }
        self.marks = Some(body.update(cx, |state, cx| {
            state.create_range_decorations_collection(Vec::new(), cx)
        }));
        self.update(body, true, cx);
    }

    pub fn update(
        &mut self,
        body: &Entity<EditorState>,
        text_changed: bool,
        cx: &mut Context<Editor>,
    ) {
        let selection = body.read(cx).selected_range();
        let selected = (!selection.is_empty()).then_some(selection);
        if self.selection == selected && (!text_changed || selected.is_none()) {
            return;
        }
        self.pending = None;
        self.selection = selected.clone();
        let Some(marks) = self.marks.clone() else {
            return;
        };
        marks.clear(cx);
        let Some(range) = selected else { return };
        let snapshot = body.read(cx).text().clone();
        let delay = cx.background_executor().timer(Duration::from_millis(70));
        self.pending = Some(cx.spawn(async move |_, cx| {
            delay.await;
            let decorations = cx
                .background_executor()
                .spawn(async move {
                    occurrences(&snapshot.to_string(), range)
                        .into_iter()
                        .map(|r| RangeDecoration::new(r).with_style(RangeDecorationStyle::Fill))
                        .collect()
                })
                .await;
            cx.update(|cx| marks.set(decorations, cx));
        }));
    }
}

fn occurrences(text: &str, selection: Range<usize>) -> Vec<Range<usize>> {
    static WORD: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\b\w+\b").unwrap());
    let Some(word) = text.get(selection.clone()) else {
        return vec![];
    };
    if word.is_empty()
        || WORD.find_at(text, selection.start).map(|m| m.range()) != Some(selection.clone())
    {
        return vec![];
    }
    WORD.find_iter(text)
        .filter(|m| m.as_str() == word && m.range() != selection)
        .map(|m| m.range())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::occurrences;

    #[test]
    fn case_sensitive_whole_words_in_utf8() {
        let text = "Лис лис Лиса Лис_1 (Лис)";
        let start = text.rfind("Лис").unwrap();
        assert_eq!(occurrences(text, 0..6), vec![start..start + 6]);
        for range in [0..0, 0..4, 2..6, 0..13, 6..7] {
            assert!(occurrences(text, range).is_empty());
        }
    }
}
