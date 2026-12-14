# Plugin Studio

The Plugin Studio adds the vtatheme plugin's extras to a theme: effects, custom waves, animations, music and system icons. Open it from the creator with the vtatheme Plugin Studio button.

A theme only uses the plugin once something is set in the studio. Vitas without the plugin still show the theme, just the normal stock way.

## The screen

- Home pages (left): pick the page to work on. Pages, their pictures and their stock waves are set on the creator's Home Pages tab.
- Layers (left, under the pages): what's on the page, front to back. Click one to change it, the eye to hide it in the preview only, or the bin to remove it from the page.
- Add to page (under the layers): pick what to add, then start from Blank or an example.
- Preview (middle): the page as the Vita draws it, using the plugin's own code. Pause stops it, Page comes into view replays the page's entrance, Sound plays the theme's music (or the simulator's), with the home screen's tap, swipe and open sounds, and everything set to follow the music moves with it, as on the Vita. Move the mouse over the preview to tilt the Vita: with Tilt motion on, the icons follow it (the wave doesn't move with the Vita's tilt). The icons are drawn in 3D as the Vita draws them, so swipe between pages to see the scroll animation and the icon layout as they will look. An open folder shows its folder layout, and swiping between the home screen and an open app's LiveArea plays the theme's LiveArea page animation.
- Settings (right): what you picked. With no layer picked it shows the page's and the whole theme's settings.

The info bar and notifications always show on the Vita, whatever is on the page.

## Adding to a page

Add to page lists what the page can take:

- Particles: petals, snow, sparkles and more, over the page.
- Wave render: the plugin draws its own wave in place of the stock one.
- Custom wave: the Vita's own wave with your colours, light and motion.

Pick one, then pick where to start from: Blank, or one of the examples or presets. Something the page can't take is greyed out, with the reason. A page can show up to 4 effects (particles and wave renders), and either a custom wave or a wave render, not both.

## Particles

Pick a particles layer to change it: picture, how many, how fast, where they start and so on. Drag the box on the preview to move where they start.

## Waves

Each page has a stock wave, chosen on the creator's Home Pages tab. Vitas without the plugin always show it.

With the plugin a page can show one of these instead:

- A custom wave: one of the Vita's waves with your own colours and motion, drawn by the Vita itself. Start from this page's wave, any stock wave, or a custom wave another page already has (then changes show on both pages). Preset loads all the values of a stock wave again, replacing what you changed. The wave keeps every value itself, so it looks the same on every Vita. Show every value lists all the numbers the Vita's wave uses, section by section, to change anything.
- A wave render: drawn by the plugin in the stock wave's place, from Blank or a preset such as PS3 style or Equaliser bars. It has its own layers, sky and music settings.

Remove either one with its bin to get the stock wave back.

Speed sets how fast the water moves. 0.025 is the speed every stock wave moves at; higher is faster, lower is calmer, and 0 stands still.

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

The home screen can follow the theme's background music. For each of Icons pulse, Icons tint and Status bar tint, pick what it follows (the whole music, bass, mids, treble, the beat, or peaks: any loud hit such as a drum or a drop), then how much (the sensitivity) and, for the tints, the colour. Off turns it off. Screen shake shakes the page (its picture, its effects and the icons; the wave and status bar stay still): switch it on, pick what it follows, and set the sensitivity. Tilt motion and Tilt strength do the same for the Vita's tilt: Off, or the icons float, turn, or both.

## System icons

The plugin can give four stock apps the theme's own icon: PS Store, Welcome Park, Panorama Camera and Package Installer. Normal themes can't change these. They're listed as icon cards, like the creator's System Icons tab, when you select the Icons layer, and at the bottom of the page settings. Replace picks a picture and turns it into the 128 x 128 icon the Vita needs; Revert goes back to the stock icon.

## Starting again

At the bottom of the page settings (click a page in the list on the left), Reset page puts that page back to stock: its effects, wave render, custom wave, hidden picture and scroll animation go, and the theme-wide settings stay. Reset the whole theme removes everything the plugin adds, so the theme becomes a plain theme that doesn't need the plugin. Both ask first.

## The with and without plugin switch

Above the creator's page preview, With vtatheme plugin and Without plugin (stock) show the theme both ways, so you can check it still looks right on a Vita without the plugin.

## Sending to the Vita

When you send a theme that uses the plugin, the app checks the Vita. If the plugin is missing or older, it asks before installing it. Installing copies vtatheme.suprx to ur0:tai and adds it to ur0:tai/config.txt for the home screen and Settings, keeping the old config.txt as ur0:tai/config_before_vtatheme.txt. Reboot the Vita afterwards.
