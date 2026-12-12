//! check_plugin_rules <theme folder or theme.xml>: lists what breaks the plugin theme rules (vta_core::plugin_rules).
//! Exit code 1 when there are errors.
use std::path::{Path, PathBuf};
use vta_core::plugin_rules::{check, Severity};

fn main() {
    let arg = std::env::args().nth(1).expect("usage: check_plugin_rules <theme folder or theme.xml>");
    let p = PathBuf::from(arg);
    let (xml, mut dir) = if p.is_dir() { (p.join("theme.xml"), p.clone()) } else { (p.clone(), p.parent().unwrap_or(Path::new(".")).to_path_buf()) };
    if let Some(pics) = std::env::args().nth(2) {
        dir = PathBuf::from(pics); // the pictures live elsewhere (a test theme.xml)
    }
    let text = std::fs::read_to_string(&xml).expect("can't read theme.xml");
    let issues = check(&text, Some(&dir));
    let mut errors = 0;
    for i in &issues {
        if i.severity == Severity::Error {
            errors += 1;
        }
        let what = if i.severity == Severity::Error { "ERROR" } else { "warn " };
        match i.background {
            Some(b) => println!("{what} background {b}: {}", i.message),
            None => println!("{what} {}", i.message),
        }
    }
    println!("{} errors, {} warnings", errors, issues.len() - errors);
    std::process::exit(if errors > 0 { 1 } else { 0 });
}
