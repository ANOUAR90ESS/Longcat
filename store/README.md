# Putting LongCut on Google Play

Everything the Play Console asks for, and where it is.

| Play Console asks for | Where it is |
|---|---|
| App bundle (.aab) | Every release's assets: `LongCut-<version>-android-arm64.aab`, signed with the same key as the APK |
| App name, short and full description | [listing.md](listing.md) - English, Arabic, Spanish, French |
| App icon, 512 x 512 | [graphics/icon-512.png](graphics/icon-512.png) |
| Feature graphic, 1024 x 500 | [graphics/feature-graphic.png](graphics/feature-graphic.png) |
| Phone screenshots, 2 to 8 | Taken on the phone (see below) |
| Privacy policy URL | `https://github.com/ANOUAR90ESS/Longcat/blob/main/PRIVACY.md` |

The graphics are drawn by `python3 store/make_graphics.py`.

## The bundle

The release workflow makes the bundle from the finished APK
(`scripts/ci/android-bundle.py`) and signs it with the repository's key
(`ANDROID_KEYSTORE`), the key every APK so far was signed with. That key is
the upload key: in Play App Signing, choose to let Google create and keep
the app signing key, and upload the bundle signed with this one.

- Package name: `com.longcut`. It can never change once the app is on
  Play. Builds before 0.2.8-alpha.62 were `app.longcut.editor`, which is on
  Play as an app of its own; a phone with one of those installs this as a
  second app beside it.
- Version name: what Play shows, `0.1.0` for the first release of
  `com.longcut`; set in mobile.yml (`ANDROID_VERSION_NAME`), for Android
  alone - the desktop builds stay 0.2.8, which their update check reads.
- Version code: rises with each release, read from its tag
  (`v0.2.8-alpha.57` is 100208057); Play takes each upload only with a
  higher one.
- Target API level 36 (Android 16), what Play takes since 31 Aug 2026; the
  native libraries load on 16 KB memory pages.

## Screenshots

Play wants at least two phone screenshots, upright, 1080 x 1920 or larger.
Take four on the phone: the editor with a video on the timeline, the Long
video sheet, the Smart edit list, and a finished Short playing.

## Answers for the App content forms

- **Ads**: no ads.
- **App access**: all functions are available without signing in. Making a
  video needs the user's own API key for an AI service; say so, and that
  the editor, captions and the on-device voices work without one.
- **Content rating**: a tool for making videos; no violence, no gambling,
  user-generated content that is not shared with other users in the app.
- **Target audience**: 18 and over (the app sends prompts to third-party
  AI services under the user's own account).
- **Data safety**:
  - Data collected: none by the developer.
  - Data shared: the text the user types (ideas, scripts, prompts) is sent
    to the AI service the user chose, with the user's own key, to make the
    video; videos are sent to YouTube only when the user uploads one.
    Mark "Data is encrypted in transit": yes. "Users can request deletion":
    everything is on the device.
- **Foreground service** (data sync): a long video goes on being made in
  the background, under a notification, after the user starts it. Play
  asks for a short video of this: start a Long video, leave the app, show
  the notification.
- **AI-generated content**: Play's policy for apps that generate content
  with AI asks for a way to report offensive output from inside the app.
  The app does not have one yet: add it before the first public release.

## A new personal developer account

Google asks a personal account created after November 2023 to run a
closed test with at least 12 testers for 14 days before the app can go to
production. Upload the bundle to the closed testing track first.
