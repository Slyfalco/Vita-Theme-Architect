// The vtatheme plugin's own WaveRender code (native/waverender, synced from the plugin by
// scripts/sync_wave_renderer.py), so previews draw the plugin's waves with the Vita's code.
fn main() {
    println!("cargo:rerun-if-changed=native/waverender");
    let mut b = cc::Build::new();
    b.file("native/waverender/glue.c").include("native/waverender").warnings(false);
    if b.get_compiler().is_like_msvc() {
        b.flag("/std:c11");
    } else {
        b.flag("-std=gnu11");
    }
    b.compile("vta_waverender");
}
