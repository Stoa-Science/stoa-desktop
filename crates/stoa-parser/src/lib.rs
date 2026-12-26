// crates/stoa-parser/src/lib.rs
//! Static reading of manuscripts. Code fences are recorded and never run.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use roxmltree::Document;

/// Which source the caller handed us. Dispatch is by content, not by executing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceFormat {
    Markdown,
    Quarto,
    Jats,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph {
        text: String,
    },
    /// Source text from a fenced chunk. `executed` is always false.
    Code {
        language: Option<String>,
        source: String,
        executed: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDocument {
    pub format: SourceFormat,
    pub title: Option<String>,
    pub plain_text: String,
    pub blocks: Vec<Block>,
}

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("JATS document could not be read: {0}")]
    Jats(String),
}

/// Parse a manuscript. `.Rmd`, `.qmd`, and Markdown share one static reader.
pub fn parse_manuscript(filename: &str, source: &str) -> Result<ParsedDocument, ParseError> {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".xml") || source.contains("<article") {
        return parse_jats(source);
    }
    let format = if lower.ends_with(".qmd") || lower.ends_with(".rmd") || source.contains("```{") {
        SourceFormat::Quarto
    } else {
        SourceFormat::Markdown
    };
    if source.trim().is_empty() {
        return Ok(ParsedDocument {
            format,
            title: None,
            plain_text: String::new(),
            blocks: Vec::new(),
        });
    }
    Ok(parse_markdown(format, source))
}

fn plain_text_from_blocks(blocks: &[Block]) -> String {
    blocks
        .iter()
        .filter_map(|block| match block {
            Block::Heading { text, .. } | Block::Paragraph { text } => Some(text.as_str()),
            Block::Code { .. } => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_code_language(kind: &CodeBlockKind<'_>) -> Option<String> {
    let CodeBlockKind::Fenced(info) = kind else {
        return None;
    };
    let token = info
        .trim()
        .trim_matches(['{', '}'])
        .split(|character: char| character.is_whitespace() || character == ',')
        .next()
        .unwrap_or("");
    if token.is_empty() {
        return None;
    }
    Some(token.to_string())
}

fn parse_markdown(format: SourceFormat, source: &str) -> ParsedDocument {
    let parser = Parser::new_ext(
        source,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH,
    );
    let mut blocks = Vec::new();
    let mut text = String::new();
    let mut heading_level = 0u8;
    let mut in_code = false;
    let mut code_language = None;
    let mut code = String::new();

    for event in parser {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                heading_level = level as u8;
                text.clear();
            }
            Event::End(TagEnd::Heading(_)) => {
                let heading = text.trim().to_string();
                blocks.push(Block::Heading {
                    level: heading_level,
                    text: heading,
                });
                text.clear();
            }
            Event::Start(Tag::Paragraph) => text.clear(),
            Event::End(TagEnd::Paragraph) => {
                let paragraph = text.trim();
                if !paragraph.is_empty() {
                    blocks.push(Block::Paragraph {
                        text: paragraph.to_string(),
                    });
                }
                text.clear();
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                in_code = true;
                code.clear();
                code_language = parse_code_language(&kind);
            }
            Event::End(TagEnd::CodeBlock) => {
                blocks.push(Block::Code {
                    language: code_language.take(),
                    source: code.trim_end().to_string(),
                    executed: false,
                });
                in_code = false;
                code.clear();
            }
            Event::Text(fragment) | Event::Code(fragment) => {
                if in_code {
                    code.push_str(&fragment);
                } else {
                    text.push_str(&fragment);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if in_code {
                    code.push('\n');
                } else {
                    text.push(' ');
                }
            }
            _ => {}
        }
    }

    let title = blocks.iter().find_map(|block| match block {
        Block::Heading { level: 1, text } => Some(text.clone()),
        _ => None,
    });
    let plain_text = plain_text_from_blocks(&blocks);

    ParsedDocument {
        format,
        title,
        plain_text,
        blocks,
    }
}

fn parse_jats(source: &str) -> Result<ParsedDocument, ParseError> {
    let document = Document::parse(source).map_err(|error| ParseError::Jats(error.to_string()))?;
    let title = document
        .descendants()
        .find(|node| node.has_tag_name("article-title"))
        .map(node_text)
        .filter(|text| !text.is_empty());
    let abstract_text = document
        .descendants()
        .find(|node| node.has_tag_name("abstract"))
        .map(|node| collapse_whitespace(&node_text(node)))
        .unwrap_or_default();
    let mut blocks = Vec::new();
    if let Some(title) = &title {
        blocks.push(Block::Heading {
            level: 1,
            text: title.clone(),
        });
    }
    if !abstract_text.is_empty() {
        blocks.push(Block::Paragraph {
            text: abstract_text,
        });
    }
    let plain_text = plain_text_from_blocks(&blocks);
    Ok(ParsedDocument {
        format: SourceFormat::Jats,
        title,
        plain_text,
        blocks,
    })
}

fn node_text(node: roxmltree::Node<'_, '_>) -> String {
    // Element::text() already returns the first text child, so only text nodes
    // are collected here. Otherwise the same characters are counted twice.
    let mut text = String::new();
    for child in node.descendants() {
        if child.is_text() {
            if let Some(value) = child.text() {
                text.push_str(value);
            }
        }
    }
    text.trim().to_string()
}

fn collapse_whitespace(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_markdown_title_and_does_not_run_code() {
        let document = parse_manuscript(
            "notes.md",
            "# Soil moisture\n\nThe sensor failed.\n\n```python\nprint('nope')\n```\n",
        )
        .unwrap();
        assert_eq!(document.title.as_deref(), Some("Soil moisture"));
        assert!(document.blocks.iter().all(|block| match block {
            Block::Code { executed, .. } => !executed,
            _ => true,
        }));
        assert!(document.plain_text.contains("sensor failed"));
        assert!(!document.plain_text.contains("print"));
    }

    #[test]
    fn quarto_chunk_is_static() {
        let document =
            parse_manuscript("analysis.qmd", "# Model\n\n```{r}\nsummary(fit)\n```\n").unwrap();
        assert_eq!(document.format, SourceFormat::Quarto);
        let code = document.blocks.iter().find_map(|block| match block {
            Block::Code {
                language,
                source,
                executed,
            } => Some((language.clone(), source.clone(), *executed)),
            _ => None,
        });
        let (language, source, executed) = code.expect("chunk");
        assert_eq!(language.as_deref(), Some("r"));
        assert!(source.contains("summary"));
        assert!(!executed);
    }

    #[test]
    fn jats_abstract_is_text_only() {
        let document = parse_manuscript(
            "paper.xml",
            r#"<article><front><article-meta><title-group><article-title>Null result</article-title></title-group><abstract><p>The treatment did nothing.</p></abstract></article-meta></front></article>"#,
        )
        .unwrap();
        assert_eq!(document.format, SourceFormat::Jats);
        assert_eq!(document.title.as_deref(), Some("Null result"));
        assert!(document.plain_text.contains("did nothing"));
    }
}
