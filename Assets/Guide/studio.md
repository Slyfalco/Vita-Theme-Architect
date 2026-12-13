# Plugin Studio

The Plugin Studio adds the vtatheme plugin's extras to a theme: effects, custom waves, animations, music and system icons. Open it from the creator with the vtatheme Plugin Studio button.

A theme only uses the plugin once something is set in the studio. Vitas without the plugin still show the theme, just the normal stock way.

## The screen

- Home pages (left): pick the page to work on. Pages, their pictures and their stock waves are set on the creator's Home Pages tab.
- Layers (left, under the pages): what's on the page, front to back. Click one to change it, or the eye to hide it in the preview only.
- Preview (middle): the page as the Vita draws it, using the plugin's own code. Pause stops it, Page comes into view replays the page's entrance, Music plays a made-up tune so music effects move.
- Examples (under the preview): starting points for particles and drawn waves. Click one to add it to the page.
- Settings (right): what you picked. With no layer picked it shows the page's and the whole theme's settings.

The info bar and notifications always show on the Vita, whatever is on the page.

## Effects

A page can have up to 4 effects. Add one from the examples, then pick its layer to change it: picture, how many, how fast, where they start and so on. For particles, drag the box on the preview to move where they start.

## Waves

Each page has a stock wave, chosen on the creator's Home Pages tab. Vitas without the plugin always show it.

With the plugin a page can show one of these instead:

- A custom wave: one of the Vita's waves with your own colours and motion, drawn by the Vita itself. Pick the wave layer, then New custom wave. Preset loads all the values of a stock wave to start from, replacing what you changed. The wave keeps every value itself, so it looks the same on every Vita. Show every value lists all the numbers the Vita's wave uses, section by section, to change anything.
- A drawn wave: drawn by the plugin in the stock wave's place, from the Waves examples. While a page has one, its stock or custom wave isn't shown; remove the drawn wave to get it back.

Speed sets how fast the water moves. The Vita's stock waves are slow on purpose; turn Speed up for water you can see moving.

## Page settings

Pick no layer to see these.

- Hide page picture: the page's picture is see-through with the plugin, so the wave, sky and effects show instead. Without the plugin the picture shows as normal. The picture layer has the same switch.
- Scroll: how the icons move when you swipe to this page. Theme default uses the whole theme's setting.

## Whole theme settings

- Default scroll: the scroll animation for pages that don't set their own.
- LiveArea swipe: the animation when you swipe between apps' LiveArea pages.
- Tilt motion and Tilt strength: the icons move as you tilt the Vita.
- Icon layout, Layout strength, Folder layout: arrange the icons on a page, or inside folders, as a book, a sphere and so on.

## Music

The home screen can follow the theme's background music. For each of Icons pulse, Icons tint and Status bar tint, pick what it follows (the whole music, bass, mids, treble or the beat), then how much and, for the tints, the colour. Off turns it off.

## System icons

The plugin can give four stock apps the theme's own icon: PS Store, Welcome Park, Panorama Camera and Package Installer. Normal themes can't change these. Pick a picture and the app turns it into the 128 x 128 icon the Vita needs. Reset goes back to the stock icon.

## The with and without plugin switch

Above the creator's page preview, With vtatheme plugin and Without plugin (stock) show the theme both ways, so you can check it still looks right on a Vita without the plugin.

## Sending to the Vita

When you send a theme that uses the plugin, the app checks the Vita. If the plugin is missing or older, it asks before installing it. Installing copies vtatheme.suprx to ur0:tai and adds it to ur0:tai/config.txt for the home screen and Settings, keeping the old config.txt as ur0:tai/config_before_vtatheme.txt. Reboot the Vita afterwards.
