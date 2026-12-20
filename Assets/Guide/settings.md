# Settings

Settings holds your defaults, the library folders and the Vita connection. Changes take effect when you click Save Changes (Ctrl+S); Cancel drops them.

## General

The General tab is in cards:

- You: Default Author Name, filled in as the author of new themes.
- Libraries: Theme Library Path is where your themes are kept. The default is a hidden app-data folder; pick your own (for example in Documents) to find and back them up easily. Existing themes are not moved. Extras Library Path is where extra files downloaded from the Community Browser go.
- Simulator: Simulator Music, a sound file of your own for the simulator to play when a theme has no music. It stays on this PC and is never put in a theme. Leave it empty for the built-in music.
- Drawing Icons: Save template PNG saves a 128 x 128 guide for drawing system icons, showing where the bubble's edge is.
- Appearance: App Theme, the look of this app, not of your Vita theme.
- Updates: Check for updates automatically on startup, and Check for updates now (only in official release builds), with the version you have.

## Connection

- PS Vita IP Address and PS Vita Port: the address VitaShell shows when its FTP server is on. The usual port is 1337.
- Hide the PS Vita's address (shown blurred): blurs the address in the app so it doesn't show in screenshots or streams. Click the field to see or edit it.
- Test Connection: checks that the app can reach the Vita.

Themes are sent to ux0:customtheme on the Vita.

How to connect to your PS Vita, at the bottom of the tab, walks through the steps: same Wi-Fi network, open VitaShell, press SELECT to start the FTP server, then type the IP and port shown.

### Theme Repository User Key

- User Key: the key the community repository gives you on your first submission. Show and Hide reveal or hide it.
- Ask for a user key when submitting without one: asks for your key before a submission if none is saved.

<!-- ai -->
## AI Icons

- Cloud AI Provider (Google Gemini): your Google API Key and the Gemini Image Model, used when the icon generator is set to Google Gemini. Gemini image models are paid; each icon is billed to your key.
- Local AI Model (This PC): Custom Model Checkpoint uses your own SD 1.5 or SDXL .safetensors file instead of the default model (File or Folder; Clear goes back). Model Architecture is Auto-detect, SD 1.5 or SDXL.
- Shared Model Cache: reuse models other apps already downloaded.
- Hugging Face User Access Token: only needed for the full FLUX.2 (Ultra+) model.
- Minimal VRAM mode: uses less GPU memory by moving work to system RAM. Slower.
- AI Storage: what the AI parts take on disk. Remove deletes one; it downloads again when needed. Remove Everything deletes them all.
<!-- /ai -->
