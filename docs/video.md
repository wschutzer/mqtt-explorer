# Video

The **Video stream** widget shows an IP camera, an MJPEG stream, or anything else
[ffmpeg](https://ffmpeg.org) can open, on a dashboard.

## What it can play

* **Built in, no ffmpeg needed:** RTSP cameras sending H.264 (decoded with [OpenH264](https://www.openh264.org)) or MJPEG, read with [retina](https://github.com/scottlamb/retina); MJPEG streams over HTTP; and JPEG snapshots over HTTP (`http://camera/snapshot.jpg`, fetched again for every frame). This covers the second ("sub") stream of most IP cameras.
* **With ffmpeg** (`sudo apt install ffmpeg`): H.265 (HEVC), HLS, MPEG-TS, HTTPS, digest logins over HTTP, and video files (played in a loop). The widget hands such streams to ffmpeg by itself, and also when the built-in decoder fails three times in a row for other reasons; without ffmpeg, the card says what is missing. Under **Decoder** you can also choose ffmpeg for every stream.

## Setting it up

* The URL usually looks like `rtsp://user:password@192.168.1.20:554/stream2`. Cameras often offer a smaller second stream (`stream2`, `subtype=1`, …): use it on dashboards, it costs much less to decode.
* **Find streams…** (in the widget's settings) helps find that URL:
  * **Scan the network** lists the cameras that answer ONVIF discovery and the hosts of your local network (`x.y.z.1–254`) with an open RTSP port (554 or 8554).
  * Click a camera (or type its address and press **Find streams**) to list its streams with codec, size, frame rate and bitrate. ONVIF cameras say which streams they have; for others, the usual addresses of common brands are tried (Hikvision, Dahua/Amcrest, Reolink, Tapo, Axis, Foscam, …). If the camera rejects the password, it stops at once, so the camera doesn't lock the account.
  * ★ marks the stream suggested for a card (the smallest H.264 one). **Preview** shows it live, **Use this stream** puts it in the widget, with the user and password.
  * The same checks work from a terminal: `mqtt-explorer --scan-cameras`, and `CAMERA_PASSWORD=… mqtt-explorer --find-streams 192.168.1.20[:554] admin`.
## Watching

* The picture is scaled to the card, at up to the chosen **frame rate** (10 fps by default). **Whole picture** shows it all with black bars, **Fill** crops the edges to fill the card, and the **crop** slider goes anywhere in between; **Stretch** fills the card with the whole picture, distorted. Live streams are timed by arrival, so cameras with erratic timestamps don't stutter or repeat frames.
* Click the picture to watch it large in a window (the stream is then decoded at the window's size).
* Each card has an **on/off switch** (bottom left; off when the app starts). Off, nothing runs for that card: no connection to the camera, no decoder, no ffmpeg, and no picture kept in memory. **Grab frame** then connects, shows a single frame and disconnects again; the frame stays on the card until the next grab or until the feed is switched on. While the feed runs, the switch shows when the pointer is over the card.
## Resources

* A stream runs only while its card is shown: switching dashboards or tabs, hiding the card or the window stops it. If the camera stops answering, the card says why and retries, waiting longer each time (up to 30 s).
* With ffmpeg, starting takes a few seconds (ffmpeg itself needs about 4 s to start on a Raspberry Pi 3); the built-in decoder starts at once. Either way, H.264 pictures appear with the camera's next key frame.
* **Hardware H.264 decoder** (with the ffmpeg decoder; off by default) uses the Raspberry Pi's decoder. On a Pi 3, copying frames out of it can cost more CPU than decoding a small stream in software; try it with big streams and compare in `top`. If the stream can't use it, the widget switches to software decoding by itself. Hovering over the card tells which decoder is in use.
## Passwords

* The camera password is kept in the settings file (readable only by you), but left out when the dashboard is exported, copied to the clipboard or shared over MQTT. When ffmpeg plays the stream, it is visible to other users of the same computer in the ffmpeg command line (`ps`); the built-in decoder doesn't expose it.
## Other

* Scripts can switch cameras: `widgets.cam.url = 'rtsp://…'`.
* No sound.
