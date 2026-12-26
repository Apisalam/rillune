import AppIntents
import Foundation
import MediaPlayer

/// What Siri, Shortcuts, Spotlight and the Action button can ask of Rillune without opening it.
/// It goes the way a button on a widget goes on Android: `_pressed` in mobile/lib/app_state.dart.
/// Only from iOS 17 on, where the system starts a closed app in the background to play.

/// The Dart side, asked from outside.
@available(iOS 17.0, *)
@MainActor
enum Outside {
  enum Trouble: Error, CustomLocalizedStringResourceConvertible {
    case starting
    var localizedStringResource: LocalizedStringResource { "Rillune is still starting. Try again in a moment." }
  }

  /// Whether a song sounds, as the lock screen has it.
  static var playing: Bool {
    let rate = MPNowPlayingInfoCenter.default().nowPlayingInfo?[MPNowPlayingInfoPropertyPlaybackRate] as? NSNumber
    return (rate?.doubleValue ?? 0) > 0
  }

  /// The app may have been closed: then the player has to start first, as for a car.
  static func press(_ what: String) async throws {
    let waited = !Phone.shared.ready
    for _ in 0..<60 where !Phone.shared.ready {
      try await Task.sleep(nanoseconds: 250_000_000)
    }
    guard Phone.shared.ready else { throw Trouble.starting }
    // It has just begun, and is about to say what kind of sound it makes.
    if waited { try await Task.sleep(nanoseconds: 700_000_000) }
    await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
      Phone.shared.ask("do", what) { _ in done.resume() }
    }
  }
}

@available(iOS 17.0, *)
struct PlayIntent: AudioPlaybackIntent {
  static let title: LocalizedStringResource = "Play"
  static let description: IntentDescription? = IntentDescription("Goes on with the song that was on last.")

  @MainActor
  func perform() async throws -> some IntentResult {
    if !Outside.playing { try await Outside.press("toggle") }
    return .result()
  }
}

@available(iOS 17.0, *)
struct PauseIntent: AudioPlaybackIntent {
  static let title: LocalizedStringResource = "Pause"
  static let description: IntentDescription? = IntentDescription("Pauses the song that plays.")

  @MainActor
  func perform() async throws -> some IntentResult {
    if Outside.playing { try await Outside.press("toggle") }
    return .result()
  }
}

@available(iOS 17.0, *)
struct PlayMixIntent: AudioPlaybackIntent {
  static let title: LocalizedStringResource = "Play my mix"
  static let description: IntentDescription? = IntentDescription("Plays the first of the mixes Rillune makes from what you listen to.")

  @MainActor
  func perform() async throws -> some IntentResult {
    try await Outside.press("play_mix")
    return .result()
  }
}

/// There without being set up: said to Siri, and offered by Spotlight and in Shortcuts.
@available(iOS 17.0, *)
struct RilluneShortcuts: AppShortcutsProvider {
  @AppShortcutsBuilder
  static var appShortcuts: [AppShortcut] {
    AppShortcut(
      intent: PlayMixIntent(),
      phrases: ["Play my mix in \(.applicationName)", "Play my \(.applicationName) mix"],
      shortTitle: "Play my mix",
      systemImageName: "sparkles"
    )
    AppShortcut(
      intent: PlayIntent(),
      phrases: ["Play \(.applicationName)", "Go on in \(.applicationName)"],
      shortTitle: "Play",
      systemImageName: "play.fill"
    )
    AppShortcut(
      intent: PauseIntent(),
      phrases: ["Pause \(.applicationName)"],
      shortTitle: "Pause",
      systemImageName: "pause.fill"
    )
  }
}
