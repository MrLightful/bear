use roxmltree::{Document, Node};

const START: &str = "\n<follow_ups>";
const END: &str = "</follow_ups>";

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PromptSuggestion {
    pub label: String,
    pub prompt: String,
}

/// The live text is a cumulative snapshot, so a possible tag prefix can be hidden
/// until the next snapshot makes it clear whether it is metadata or reply text.
pub(super) fn visible_stream(text: &str) -> &str {
    if let Some((body, _)) = text.split_once(START) {
        return body.trim_end();
    }
    let hold = (2..START.len())
        .rev()
        .find(|&length| text.ends_with(&START[..length]))
        .unwrap_or(0);
    &text[..text.len() - hold]
}

pub(super) fn split(answer: &str) -> (&str, Vec<PromptSuggestion>) {
    let Some((body, metadata)) = answer.rsplit_once(START) else {
        return (answer, Vec::new());
    };
    if body.trim().is_empty()
        || metadata
            .split_once(END)
            .is_some_and(|(_, tail)| !tail.trim().is_empty())
    {
        return (answer, Vec::new());
    }
    let block = &answer[body.len()..];
    (body.trim_end(), parse(block).unwrap_or_default())
}

fn parse(block: &str) -> Option<Vec<PromptSuggestion>> {
    let doc = Document::parse(block).ok()?;
    let root = doc.root_element();
    let entries = elements(root, "follow_ups")?;
    if entries.len() > 3 {
        return None;
    }
    let mut suggestions = Vec::<PromptSuggestion>::new();
    for entry in entries {
        let [label, prompt] = elements(entry, "follow_up")?.try_into().ok()?;
        let label = field(label, "label")?;
        let prompt = field(prompt, "prompt")?;
        if !(1..=3).contains(&label.split_whitespace().count())
            || label.chars().any(char::is_control)
            || prompt.is_empty()
        {
            return None;
        }
        if !suggestions.iter().any(|existing| {
            existing.label.to_lowercase() == label.to_lowercase() || existing.prompt == prompt
        }) {
            suggestions.push(PromptSuggestion { label, prompt });
        }
    }
    Some(suggestions)
}

fn elements<'a, 'input>(node: Node<'a, 'input>, tag: &str) -> Option<Vec<Node<'a, 'input>>> {
    if !node.has_tag_name(tag)
        || node.children().any(|child| {
            !child.is_element() && !child.text().is_some_and(|text| text.trim().is_empty())
        })
    {
        return None;
    }
    Some(node.children().filter(Node::is_element).collect())
}

fn field(node: Node<'_, '_>, tag: &str) -> Option<String> {
    if !node.has_tag_name(tag) || node.children().any(|child| !child.is_text()) {
        return None;
    }
    Some(
        node.children()
            .filter_map(|child| child.text())
            .collect::<String>()
            .trim()
            .to_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn final_message_separates_xml_from_the_answer() {
        let message = "All done.\n\n<follow_ups>\n<follow_up><label>Run tests</label><prompt>Run &lt;tests&gt; &amp; report.\nInclude failures.</prompt></follow_up>\n</follow_ups>";
        let (answer, suggestions) = split(message);
        assert_eq!(answer, "All done.");
        assert_eq!(suggestions[0].label, "Run tests");
        assert_eq!(
            suggestions[0].prompt,
            "Run <tests> & report.\nInclude failures."
        );
        assert_eq!(split("All done."), ("All done.", vec![]));
        assert_eq!(
            split("All done.\n<follow_ups>\n<broken"),
            ("All done.", vec![])
        );
        let example = "Example:\n```xml\n<follow_ups>\n</follow_ups>\n```";
        assert_eq!(split(example), (example, vec![]));
    }

    #[test]
    fn tag_never_leaks_across_stream_snapshots() {
        let raw = "Done.\n<follow_ups>\n<follow_up>metadata</follow_up>\n</follow_ups>";
        for index in "Done.\n<".len()..=raw.len() {
            assert_eq!(visible_stream(&raw[..index]), "Done.");
        }
        assert_eq!(
            visible_stream("Done.\n<ordinary text>"),
            "Done.\n<ordinary text>"
        );
    }
}
