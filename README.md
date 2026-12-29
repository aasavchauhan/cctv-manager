<p align="center"><img src="desktop/assets/icon.png" width="112" alt=""></p>
<h1 align="center">CCTV Manager</h1>
<p align="center">One simple app for your own security cameras.<br>For Android and Windows. Free, no cloud, no ads.</p>
<p align="center">
  <a href="../../releases/latest"><b>Download</b></a> ·
  <a href="#start">Start</a> ·
  <a href="#cameras-that-work">Cameras</a> ·
  <a href="#faqs">FAQs</a> ·
  <a href="CONTRIBUTING.md">Help out</a>
</p>
<p align="center"><sub>Made with ❤️ in India</sub></p>

<p align="center">
  <img src="docs/home.png" width="24%" alt="Home page with the last picture of each camera">
  <img src="docs/live.png" width="24%" alt="Live view with three cameras">
  <img src="docs/recordings.png" width="24%" alt="Old recordings with a time ruler">
  <img src="docs/family.png" width="24%" alt="Family members who may watch">
</p>
<p align="center"><sub>The pictures come from a pretend recorder with drawn scenes and made-up names.</sub></p>

The apps that come with many cameras are slow, full of ads, or want an account. This one shows your cameras at a glance and talks only to them.

## What it does

- **One password.** Sign in to your recorder once and see every camera.
- **A calm home page** with the last picture of each camera. It uses no video data until you open Live.
- **Live view** of all cameras. The layout fits itself to the number of cameras. One tap shows a camera in full quality, with zoom and sound.
- **Photos and recordings**, saved on your phone or PC in the camera's own quality.
- **Old recordings** from the recorder: pick a day and drag the time ruler.
- **Family.** Invite someone with a link or a QR code and a code. They can watch but not change anything, and you can remove them at any time.
- **Camera settings:** picture, day and night, video quality, microphone, text on the video, clock, network address, restart.
- **Light and dark.** The phone app can also lock itself with your fingerprint.
- **Private.** Passwords stay encrypted on your device. Your video and logins go only to your own cameras.

## Start

1. Get the app from the [latest release](../../releases/latest).
   - **Android 10 or newer:** open the `.apk` file on your phone and allow the installation.
   - **Windows 10 or 11:** unpack the whole `.zip` file first, then start `CCTV Manager.exe` from the new folder.
2. Join the same Wi-Fi as your cameras.
3. Choose your recorder or camera and type its password. That is the password of the device itself, often set by the person who installed it.

Android and Windows may warn that they do not know the app, because it is not in their stores. Get it only from this page. On some PCs "Smart App Control" blocks apps like this one. The app cannot run there yet.

The apps do not look for new versions by themselves. "Look for a new version" in the settings opens the download page.

### Watch from anywhere

Set up a VPN at home, for example WireGuard on your router or on a small always-on computer. Turn it on when you are away, and the app works as if you were at home. Settings are locked when the app sees that you are away, so a mistake cannot cut a camera off.

Please do not open your camera's ports to the internet. That is how cameras get broken into.

## Cameras that work

The app uses [ONVIF](https://www.onvif.org), a standard that most IP cameras share, whatever the brand.

| Brand | Live video, photos, settings | Old recordings, family | What you need to do |
| --- | --- | --- | --- |
| **CP PLUS** | yes | yes | Nothing |
| **Dahua** | yes | yes, same system as CP PLUS | Nothing |
| **Trueview** | models with ONVIF | not yet | Nothing |
| **Hikvision** | yes | not yet | [Switch on ONVIF](https://supportusa.hikvision.com/support/solutions/articles/17000128730-how-do-i-enable-onvif-on-a-hikvision-camera-) and add a user for it |
| **TP-Link Tapo** | yes, not battery models | not yet | [Make a camera account](https://www.tp-link.com/support/faq/2680/) in the Tapo app |
| **Imou, EZVIZ** | some models | not yet | Switch on ONVIF or RTSP in their app |
| **Prama, Godrej, Honeywell, Uniview, Zebronics, Secureye, others** | if the box or manual says ONVIF | not yet | Switch on ONVIF if it is off |
| Ring, Nest, most Xiaomi and battery cameras | no | no | They only work with their maker's app |

**What has been tried so far:** finding, signing in, live video, photos, recording, old recordings, the family list and the brightness setting with CP PLUS cameras (CP-UNC-TA21L3B, CP-UNC-TA41L3B) and a CP-UNR-104F1 recorder. The other settings and joining with an invite were tried only with a pretend recorder. Everything else in this table comes from the makers' documents and still needs someone to try it.

**Did yours work?** [Tell us](../../issues/new?template=camera.yml). It takes a minute and helps the next person.

## FAQs

<details><summary>Which password do I need?</summary>

The password of the recorder or camera itself, not the one of your Wi-Fi. The user name is usually `admin`. The person who installed the cameras often chose the password.

</details>

<details><summary>The app does not find my cameras</summary>

Join the same Wi-Fi as the cameras, not a guest Wi-Fi, and check that the recorder is on. You can also type the address, which the recorder shows in its menu under Network.

</details>

<details><summary>It says the password is wrong, but it is right</summary>

Check capital letters. After a few wrong tries most devices lock themselves for about half an hour, even for the right password. Hikvision needs a separate user that you add under ONVIF.

</details>

<details><summary>Can I watch when I am not at home?</summary>

Yes, with a VPN to your home. Many routers have one built in. Please do not open your cameras to the internet without one.

</details>

<details><summary>Does the app send my video or password anywhere?</summary>

No. Your video and password go only to your own cameras. To find them, the app also asks the other devices on your network whether they are a camera. There is no account and no cloud.

</details>

<details><summary>Can it tell me when something moves?</summary>

Not yet. It is on the list.

</details>

<details><summary>What does it cost?</summary>

Nothing. No ads, no subscription. Volunteers make it.

</details>

More answers are in the app, under Settings, FAQs. Something else? [Open an issue](../../issues/new/choose).

## Not there yet

- Alerts when something moves
- Family logins of a second recorder
- Screen readers in the Windows app
- Old recordings and family for Hikvision and other brands
- Play Store and iPhone

Want to build one of these? Start with [CONTRIBUTING.md](CONTRIBUTING.md). A pretend camera is included, so you do not need a real one.

## How it is built

| Folder | What it is |
| --- | --- |
| [`core`](core) | Finding cameras, signing in, settings and video, in Rust. Both apps use it. |
| [`android`](android) | The phone app, in Kotlin with Jetpack Compose. Video runs on the phone's own video chip. |
| [`tools`](tools) | A script that writes the list of credits. |
| [`desktop`](desktop) | The Windows app, in Rust with egui. Video is decoded by [FFmpeg](https://ffmpeg.org). |

## Credits

This app stands on the work of many people: [Rust](https://www.rust-lang.org), [rustls](https://github.com/rustls/rustls), [egui](https://github.com/emilk/egui), [Kotlin](https://kotlinlang.org), [Jetpack Compose and Material Icons](https://developer.android.com/jetpack), [FFmpeg](https://ffmpeg.org) and many small libraries. [CREDITS.txt](CREDITS.txt) names all of them with their licenses. It is in both apps too.

The name, the icon, the drawings and the pretend camera scenes were made for this project.

## License

[MIT](LICENSE). Use it, change it, share it. The Windows download also contains FFmpeg, a separate program under the [GPL](https://www.gnu.org/licenses/gpl-3.0.html), built by [gyan.dev](https://www.gyan.dev/ffmpeg/builds). Its source code is at [ffmpeg.org](https://ffmpeg.org/download.html), and "FFmpeg build.txt" in the download names every part of it.

This project is not connected to any camera maker or to ONVIF. Brand names belong to their owners. Use it only with cameras you own or may use.
