use crate::Result;
use crate::knowledge::Excerpt;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Heading {
    pub(crate) title: String,
    pub(crate) level: u8,
    pub(crate) start_line: usize,
    pub(crate) end_line: usize,
}

pub fn line_count(body: &str) -> usize {
    if body.is_empty() {
        0
    } else {
        body.split('\n').count()
    }
}

pub fn outline(body: &str) -> Vec<Heading> {
    let mut offsets = vec![0];
    offsets.extend(body.match_indices('\n').map(|(n, _)| n + 1));
    let line_count = line_count(body);
    let mut headings: Vec<Heading> = vec![];
    let mut open: Vec<usize> = vec![];
    let mut current = None;
    for (event, span) in Parser::new(body).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let line = offsets.partition_point(|n| *n <= span.start);
                while let Some(&idx) = open.last() {
                    if headings[idx].level < level as u8 {
                        break;
                    }
                    headings[idx].end_line = line - 1;
                    open.pop();
                }
                current = Some(Heading {
                    title: String::new(),
                    level: level as u8,
                    start_line: line,
                    end_line: line_count,
                });
            }
            Event::Text(s) | Event::Code(s) => {
                if let Some(h) = &mut current {
                    h.title.push_str(&s)
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(h) = current.take() {
                    open.push(headings.len());
                    headings.push(h)
                }
            }
            _ => {}
        }
    }
    headings
}

#[derive(Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
#[cfg_attr(doc, doc = "One Markdown selector for a particular document version.")]
pub enum Section {
    #[cfg_attr(
        doc,
        doc = "Unique heading title including its nested sections in the result."
    )]
    Heading(String),
    #[cfg_attr(doc, doc = "Explicit line range.")]
    Lines {
        #[serde(rename = "startLine")]
        #[cfg_attr(doc, doc = "One-based first line.")]
        start: usize,
        #[serde(rename = "lineCount")]
        #[cfg_attr(doc, doc = "Number of lines to include.")]
        count: usize,
    },
}

pub fn sections(body: &str, headings: &[Heading], parts: &[Section]) -> Result<Vec<Excerpt>> {
    ensure!((1..=20).contains(&parts.len()), "invalid_sections");
    let lines: Vec<_> = if body.is_empty() {
        vec![]
    } else {
        body.split('\n').collect()
    };
    let mut ranges = vec![];
    for part in parts {
        let range = match part {
            Section::Heading(title) => {
                let mut found = headings.iter().filter(|h| h.title == *title);
                let h = found
                    .next()
                    .ok_or_else(|| crate::Error::from_code("heading_not_found"))?;
                ensure!(found.next().is_none(), "ambiguous_heading");
                (h.start_line, h.end_line)
            }
            Section::Lines { start, count } => {
                ensure!(
                    (1..=1000).contains(count) && *start > 0 && *start <= lines.len(),
                    "body_range_out_of_bounds"
                );
                (*start, lines.len().min(*start + *count - 1))
            }
        };
        ranges.push(range);
    }
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = vec![];
    for (start, end) in ranges {
        if let Some(tail) = merged.last_mut()
            && start <= tail.1 + 1
        {
            tail.1 = tail.1.max(end)
        } else {
            merged.push((start, end))
        }
    }
    merged
        .into_iter()
        .map(|(start_line, end_line)| {
            ensure!(
                start_line > 0 && start_line <= end_line && end_line <= lines.len(),
                "invalid_knowledge_revision"
            );
            Ok(Excerpt {
                start_line,
                end_line,
                content: lines[start_line - 1..end_line].join("\n"),
            })
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundaries() {
        let doc = "# **План**\n> ## Дальше\n\n- пункт\n\n```md\n# hidden\n```\n# Итог\n";
        let h = outline(doc);
        assert_eq!(h.len(), 3);
        assert_eq!(h[0].end_line, 8);
        assert_eq!(h[1].start_line, 2);
        let parts = sections(
            doc,
            &h,
            &[
                Section::Heading("План".into()),
                Section::Lines { start: 5, count: 4 },
            ],
        )
        .unwrap();
        assert_eq!(
            serde_json::json!(parts),
            serde_json::json!([{
                "startLine": 1, "endLine": 8,
                "content": doc.strip_suffix("\n# Итог\n").unwrap()
            }])
        );
        let err = sections(
            doc,
            &h,
            &[Section::Lines {
                start: usize::MAX,
                count: 1,
            }],
        )
        .unwrap_err();
        assert_eq!(
            crate::error::Failure::from(&err).code,
            "body_range_out_of_bounds"
        );
    }
}
