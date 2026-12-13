//! The Guide page: how to use the app and the vtatheme plugin, from Markdown pages. The plugin
//! pages are copies of the plugin repo's README.md and docs/theme-xml.md, so the app and the repo
//! say the same thing (copy them again when they change).

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{AppWindow, Guide, GuideBlock, GuideTopic};

const APP: &str = "USING THE APP";
const PLUGIN: &str = "VTATHEME PLUGIN";

/// (group, topic, Markdown).
const TOPICS: &[(&str, &str, &str)] = &[
    (APP, "Getting started", include_str!("../../../Assets/Guide/getting-started.md")),
    (APP, "Theme Library", include_str!("../../../Assets/Guide/library.md")),
    (APP, "Theme Creator", include_str!("../../../Assets/Guide/creator.md")),
    (APP, "Plugin Studio", include_str!("../../../Assets/Guide/studio.md")),
    (APP, "AI Icons", include_str!("../../../Assets/Guide/ai-icons.md")),
    (APP, "Community Browser", include_str!("../../../Assets/Guide/community.md")),
    (APP, "Settings", include_str!("../../../Assets/Guide/settings.md")),
    (PLUGIN, "What it does", include_str!("../../../Assets/Guide/plugin.md")),
    (PLUGIN, "theme.xml reference", include_str!("../../../Assets/Guide/theme-xml.md")),
];

/// The topics this build has (the AI icon page only in the AI edition).
fn topics() -> Vec<&'static (&'static str, &'static str, &'static str)> {
    TOPICS.iter().filter(|t| cfg!(feature = "icon-ai") || t.1 != "AI Icons").collect()
}

/// The part of a page meant for theme makers: the README's sections from Building on are for
/// people building the plugin. Text between `<!-- ai -->` and `<!-- /ai -->` is about the AI
/// icon generator, so it's only kept in the AI edition.
fn page(md: &str) -> String {
    let md = md.find("\n## Building").map(|at| &md[..at]).unwrap_or(md);
    edition(md, cfg!(feature = "icon-ai"))
}

fn edition(md: &str, ai: bool) -> String {
    let mut out = String::new();
    let mut in_ai = false;
    for line in md.lines() {
        match line.trim() {
            "<!-- ai -->" => in_ai = true,
            "<!-- /ai -->" => in_ai = false,
            _ if in_ai && !ai => {}
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

fn show(app: &AppWindow, i: usize) {
    let g = app.global::<Guide>();
    let list = topics();
    let i = i.min(list.len() - 1);
    g.set_topic(i as i32);
    g.set_blocks(ModelRc::new(VecModel::from(parse(&page(list[i].2)))));
}

/// Fills in the topic list and shows the first page.
pub fn init(app: &AppWindow) {
    let list = topics();
    let topics: Vec<GuideTopic> = list
        .iter()
        .enumerate()
        .map(|(i, (group, title, _))| GuideTopic {
            title: (*title).into(),
            group: (*group).into(),
            first: i == 0 || list[i - 1].0 != *group,
        })
        .collect();
    let g = app.global::<Guide>();
    g.set_topics(ModelRc::new(VecModel::from(topics)));
    let w = app.as_weak();
    g.on_show(move |i| {
        if let Some(app) = w.upgrade() {
            show(&app, i.max(0) as usize);
        }
    });
    show(app, 0);
}

const TITLE: i32 = 0;
const HEADING: i32 = 1;
const SUBHEADING: i32 = 2;
const PARAGRAPH: i32 = 3;
const BULLET: i32 = 4;
const CODE: i32 = 5;
const ROW: i32 = 6;
const HEADER_ROW: i32 = 7;

fn block(kind: i32, text: String, cells: Vec<String>) -> GuideBlock {
    GuideBlock {
        kind,
        text: text.into(),
        cells: ModelRc::new(VecModel::from(cells.into_iter().map(SharedString::from).collect::<Vec<_>>())),
    }
}

/// Inline Markdown to plain text: `code`, **bold** and *emphasis* marks go, links keep their text.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('[') {
        let (before, after) = rest.split_at(i);
        out.push_str(before);
        match (after.find("]("), after.find(')')) {
            (Some(close), Some(end)) if close < end => {
                out.push_str(&after[1..close]);
                rest = &after[end + 1..];
            }
            _ => {
                out.push('[');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace('`', "")
}

fn cells(line: &str) -> Vec<String> {
    let t = line.trim().trim_start_matches('|').trim_end_matches('|');
    t.split('|').map(|c| plain(c.trim())).collect()
}

fn is_rule(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('|') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// The blocks of a Markdown page (headings, paragraphs, bullets, code, tables).
pub fn parse(md: &str) -> Vec<GuideBlock> {
    let mut out = Vec::new();
    let mut para: Vec<String> = Vec::new();
    let mut bullet: Option<String> = None;
    let mut code: Option<Vec<String>> = None;
    let mut table_rows = 0;
    let flush = |out: &mut Vec<GuideBlock>, para: &mut Vec<String>, bullet: &mut Option<String>| {
        if !para.is_empty() {
            out.push(block(PARAGRAPH, plain(&para.join(" ")), Vec::new()));
            para.clear();
        }
        if let Some(b) = bullet.take() {
            out.push(block(BULLET, plain(&b), Vec::new()));
        }
    };
    for line in md.lines() {
        if let Some(lines) = &mut code {
            if line.trim_start().starts_with("```") {
                out.push(block(CODE, lines.join("\n"), Vec::new()));
                code = None;
            } else {
                lines.push(line.to_string());
            }
            continue;
        }
        let t = line.trim();
        if t.starts_with("```") {
            flush(&mut out, &mut para, &mut bullet);
            code = Some(Vec::new());
            continue;
        }
        if t.starts_with('|') {
            flush(&mut out, &mut para, &mut bullet);
            if !is_rule(t) {
                out.push(block(if table_rows == 0 { HEADER_ROW } else { ROW }, String::new(), cells(t)));
                table_rows += 1;
            }
            continue;
        }
        table_rows = 0;
        if t.is_empty() {
            flush(&mut out, &mut para, &mut bullet);
            continue;
        }
        if let Some(h) = t.strip_prefix('#') {
            flush(&mut out, &mut para, &mut bullet);
            let level = 1 + h.chars().take_while(|c| *c == '#').count();
            let kind = match level {
                1 => TITLE,
                2 => HEADING,
                _ => SUBHEADING,
            };
            out.push(block(kind, plain(h.trim_start_matches('#').trim()), Vec::new()));
            continue;
        }
        if let Some(b) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            flush(&mut out, &mut para, &mut bullet);
            bullet = Some(b.to_string());
            continue;
        }
        match &mut bullet {
            // (an indented line carries on the bullet)
            Some(b) if line.starts_with(' ') => {
                b.push(' ');
                b.push_str(t);
            }
            _ => {
                if let Some(b) = bullet.take() {
                    out.push(block(BULLET, plain(&b), Vec::new()));
                }
                para.push(t.to_string());
            }
        }
    }
    if let Some(lines) = code {
        out.push(block(CODE, lines.join("\n"), Vec::new()));
    }
    flush(&mut out, &mut para, &mut bullet);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_parts_only_in_the_ai_edition() {
        let md = "a\n<!-- ai -->\nb\n<!-- /ai -->\nc\n";
        assert_eq!(edition(md, true), "a\nb\nc\n");
        assert_eq!(edition(md, false), "a\nc\n");
    }

    #[test]
    fn markdown_blocks() {
        let b = parse("# T\n\nSome `x` and [a link](http://x).\nMore.\n\n- one\n  still one\n- two\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n```xml\n<a/>\n```\n");
        let k: Vec<i32> = b.iter().map(|b| b.kind).collect();
        assert_eq!(k, vec![TITLE, PARAGRAPH, BULLET, BULLET, HEADER_ROW, ROW, CODE]);
        assert_eq!(b[1].text, "Some x and a link. More.");
        assert_eq!(b[2].text, "one still one");
        assert_eq!(b[6].text, "<a/>");
    }
}
