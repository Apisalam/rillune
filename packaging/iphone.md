# Rillune on an iPhone or iPad

`Rillune-<version>.ipa` has no signature: Apple lets nobody give out signed apps but through its store or a paid account. Whoever installs it signs it with an Apple ID of their own. A free one is enough; then it has to be renewed every seven days, which AltStore does by itself.

## With AltStore (Windows or Mac)

1. Install [AltServer](https://altstore.io) on the computer and AltStore on the iPhone, as it says there.
2. In AltStore, Sources, add `https://raw.githubusercontent.com/Apisalam/rillune/main/packaging/altstore.json`, and install Rillune. Or open the downloaded `.ipa` with AltStore.
3. On the iPhone: Settings, General, VPN & Device Management, trust your own Apple ID; and Settings, Privacy & Security, Developer Mode, on.

Music of your own goes into Files, On My iPhone, Rillune.

## With Xcode (Mac)

`tools/build-ios.sh phone` builds the core and the app. Open `mobile/ios/Runner.xcworkspace`, choose your team under Signing & Capabilities and another bundle identifier, and press Run with the iPhone connected.

## CarPlay

There is nothing to turn on: when the iPhone is connected to a car with CarPlay, by cable or without, Rillune is on the car's screen by itself, among the apps and under Now Playing. Without anything more a car shows what plays, the cover and the buttons.

Rillune's own lists on the car's screen are finished and tried in the simulator. On a real iPhone iOS shows them only when the app is signed with Apple's CarPlay entitlement:

1. A paid Apple Developer account (99 dollars a year).
2. Ask for "CarPlay audio app" at <https://developer.apple.com/contact/carplay/>. Apple decides.
3. With the profile it then gives: add `CODE_SIGN_ENTITLEMENTS=Runner/CarPlay.entitlements` to `mobile/ios/Flutter/Release.xcconfig` and sign in Xcode.
