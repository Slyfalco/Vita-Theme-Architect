//! Plugin themes: the plugin's parts of theme.xml (per-background extras and
//! `HomeProperty/m_vtaExtensions`) survive a read and write unchanged, in the places the
//! plugin reads them from.

use vta_core::theme::{parse_theme_xml_str, theme_xml_string};

const PLUGIN_THEME: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<theme format-ver="01.00" package="0">
	<HomeProperty>
		<m_bgParam>
			<BackgroundParam>
				<m_imageFilePath>br1.png</m_imageFilePath>
				<m_thumbnailFilePath>tbr1.png</m_thumbnailFilePath>
				<m_waveType>12</m_waveType>
				<m_fontColor>ffffffff</m_fontColor>
				<m_fontShadow>1</m_fontShadow>
				<m_customWave>2</m_customWave>
				<m_effects>1 3</m_effects>
			</BackgroundParam>
			<BackgroundParam>
				<m_imageFilePath>br2.png</m_imageFilePath>
				<m_thumbnailFilePath>tbr2.png</m_thumbnailFilePath>
				<m_waveType>4</m_waveType>
				<m_fontColor>ffffffff</m_fontColor>
				<m_fontShadow>1</m_fontShadow>
				<m_hideImage>1</m_hideImage>
				<m_scrollAnimation>0</m_scrollAnimation>
			</BackgroundParam>
		</m_bgParam>
		<m_vtaExtensions version="1" themeId="abc-123">
			<!-- waves -->
			<m_customWaves>
				<CustomWave id="2" name="Dusk &amp; dawn" basedOn="stock:12">
					<Material>
						<color r="0.5" g="0.2" b="0.9" a="1"/>
					</Material>
				</CustomWave>
			</m_customWaves>
			<m_effects>
				<Effect id="1" image="sakura.png" attach="background">
					<Emitter rate="4" life="6 9" size="20 40"/>
				</Effect>
			</m_effects>
			<m_systemIcons>
				<m_store>
					<m_iconFilePath>icon_store.png</m_iconFilePath>
				</m_store>
			</m_systemIcons>
		</m_vtaExtensions>
	</HomeProperty>
</theme>
"#;

#[test]
fn plugin_parts_survive_a_save() {
    let data = parse_theme_xml_str(PLUGIN_THEME).unwrap();
    assert!(!data.plugin.is_empty());
    assert_eq!(data.plugin.backgrounds.get(&1).map(Vec::len), Some(2));
    assert_eq!(data.plugin.backgrounds.get(&2).map(Vec::len), Some(2));
    assert!(data.plugin.extensions.is_some());

    let written = theme_xml_string(&data);
    let again = parse_theme_xml_str(&written).unwrap();
    assert_eq!(again.plugin, data.plugin, "plugin parts changed in a write/read round trip");
    // and a second save is identical (stable)
    assert_eq!(theme_xml_string(&again), written);

    // in the places the plugin reads: after a background's official children, and the
    // extensions block straight after m_bgParam
    assert!(written.contains(
        "\t\t\t\t<m_fontShadow>1</m_fontShadow>\n\t\t\t\t<m_customWave>2</m_customWave>\n\t\t\t\t<m_effects>1 3</m_effects>\n\t\t\t</BackgroundParam>"
    ));
    assert!(written.contains("\t\t</m_bgParam>\n\t\t<m_vtaExtensions version=\"1\" themeId=\"abc-123\">\n\t\t\t<!-- waves -->\n"));
    assert!(written.contains("<CustomWave id=\"2\" name=\"Dusk &amp; dawn\" basedOn=\"stock:12\">"));
    assert!(written.contains("\t\t\t\t\t\t<color r=\"0.5\" g=\"0.2\" b=\"0.9\" a=\"1\"/>\n"));
    assert!(written.contains("<m_iconFilePath>icon_store.png</m_iconFilePath>"));
}

#[test]
fn themes_without_plugin_parts_get_none() {
    let plain = PLUGIN_THEME
        .lines()
        .filter(|l| {
            !["m_customWave>", "m_effects>", "m_hideImage>", "m_scrollAnimation>"].iter().any(|t| l.contains(t))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let start = plain.find("\t\t<m_vtaExtensions").unwrap();
    let end = plain.find("</m_vtaExtensions>").unwrap() + "</m_vtaExtensions>\n".len();
    let plain = format!("{}{}", &plain[..start], &plain[end..]);
    let data = parse_theme_xml_str(&plain).unwrap();
    assert!(data.plugin.is_empty());
    assert!(!theme_xml_string(&data).contains("m_vtaExtensions"));
}
