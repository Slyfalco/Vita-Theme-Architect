# Theme Creator

The Theme Creator is where a theme is made or changed. New Theme (Ctrl+N) starts an empty one; Edit Theme in the library opens an existing one.

The tabs along the top hold the theme's parts. The PS Vita Simulator on the right shows the result as you work.

## Main

- Theme Descriptor & Meta: the theme's title, author and version. The counters show how many characters are left.
- Master Image & Media Assets: Lock Screen and Home Page 1 pictures, plus the LiveArea, Lockscreen and Thumbnail previews. Fields marked with * are required.
- Previews are made from the simulator when you save. Browse picks your own thumbnail instead; Remove goes back to the made one. A thumbnail that came with the theme (made by hand, with another tool or on another PC) counts as your own and is kept; its row says "Came with the theme", and Make automatically has it made from the simulator instead for this theme. For a theme that uses the plugin, a second set is made in the plugin's look, which Settings on the Vita shows while the plugin is on (the stock set stays for a Vita without it); a thumbnail you picked yourself is kept either way.

Pictures are resized to the Vita sizes and turned into 8-bit PNGs when you build, so any PNG or JPG works.

## Home Pages (2-10)

The Vita has up to 10 home pages. Page 1's picture is set on the Main tab.

- Add Home Page: adds the next page. Pick a PNG or JPG for it.
- Wave: the stock wave shown on that page.
- Font: the text colour for that page, when Use one font color for all pages is off on the Colors & UI Images tab.

## System Icons

The 17 icons of the Vita's own apps, at 128 x 128. Search and the All, Customised and System filters help find one.

- Replace: pick a picture for the icon.
- Revert: go back to the Vita's own icon.

An empty slot keeps the console's own icon and adds nothing to the theme.

## Colors & UI Images

- System Accent & Interface Colors: the colours for the start screen, the info bar and the home screen text. Click a colour to change it. Colours have an alpha value first (AARRGGBB).
- Use one font color for all pages: one text colour for every home page. Untick it to set one per page on the Home Pages tab.
- LiveArea & UI Chrome Assets: the page indicator dots and the notification icons. All optional.

## The simulator

The PS Vita Simulator shows the theme as the Vita draws it. Tap the bubbles, the folder or the top-right circle; on the lock screen, peel the top-right corner to unlock. Home Screen and Lock Screen switch between the two. The buttons above it send a sample notification and mute or unmute the theme's music and sounds. A theme without music plays built-in music (or your own, set in Settings). With the plugin look, whatever the theme sets to follow the music moves with it. Moving the mouse over the simulator tilts the Vita, for a theme whose icons follow the tilt (Tilt motion in the Plugin Studio).

When the theme uses the vtatheme plugin, With vtatheme plugin and Without plugin (stock) show it both ways, so you can check it on a Vita without the plugin.

Under the simulator, Required and Checks show what's still missing or worth a look before you build.

## Background music

Background Music (BGM) is optional. Browse picks a sound file; most audio formats work, and they are turned into AT9 when you build. An AT9 file is used as it is. Loop start (sample) sets where the music loops back to; 0 loops the whole track. Remove takes the music out.

## Saving

Build & Save Theme (Ctrl+S) checks the theme, builds it and saves it in the library. If you leave with unsaved changes, the app asks first.

## More tools

- vtatheme Plugin Studio: adds plugin effects, custom waves, music effects and system icons. It has its own guide.
<!-- ai -->
- AI Icon Generator (Ctrl+G): makes the 17 system icons from the theme's wallpapers. It has its own guide.
<!-- /ai -->
