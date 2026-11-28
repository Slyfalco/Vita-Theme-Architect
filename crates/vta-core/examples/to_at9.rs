//! Dev tool: encode an audio file to AT9 with a whole-song loop, the same way a
//! theme's BGM is built. `cargo run -p vta-core --example to_at9 -- <in> <out.at9>`
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (src, dest) = match (args.get(1), args.get(2)) {
        (Some(s), Some(d)) => (s, d),
        _ => {
            eprintln!("usage: to_at9 <input> <output.at9>");
            std::process::exit(2);
        }
    };
    match vta_core::build::convert_to_at9(std::path::Path::new(src), std::path::Path::new(dest), None, &|_, _| {}) {
        Ok(warning) => {
            if let Some(w) = warning {
                eprintln!("{w}");
            }
            println!("wrote {dest} ({} bytes)", std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0));
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
