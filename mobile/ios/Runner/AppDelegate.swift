import AVFoundation
import AVKit
import CarPlay
import Flutter
import Network
import UIKit

@main
@objc class AppDelegate: FlutterAppDelegate {
  /// One for the phone's screen and the car's: either may be there without the other.
  static let engine = FlutterEngine(name: "rillune", project: nil, allowHeadlessExecution: true)

  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    AppDelegate.engine.run()
    GeneratedPluginRegistrant.register(with: AppDelegate.engine)
    Phone.shared.attach(AppDelegate.engine.binaryMessenger)
    Phone.leaveOutOfBackup()
    // The system's own sound service fell over and is there again: it has forgotten what this
    // app is, and every output from before is dead. Said anew, the next play is heard, and in
    // the background too.
    NotificationCenter.default.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: .main) { _ in
      try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .default)
      Phone.shared.ask("route", "gone") { _ in }
    }
    // Headphones taken off: the sound pauses there, as in every player on an iPhone, and the
    // output is opened anew on the speaker, so that the next play is heard. Before, the old
    // output stayed and the song stood still "loading" until the app was closed.
    NotificationCenter.default.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { note in
      guard let raw = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt,
            let reason = AVAudioSession.RouteChangeReason(rawValue: raw) else { return }
      switch reason {
      case .oldDeviceUnavailable: Phone.shared.ask("route", "gone") { _ in }
      case .newDeviceAvailable, .override, .routeConfigurationChange: Phone.shared.ask("route", "new") { _ in }
      default: break
      }
    }
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }

  /// Which screen is meant: Flutter knows only the phone's.
  override func application(_ application: UIApplication, configurationForConnecting session: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
    NSLog("Rillune: a screen connects, %@", session.role.rawValue)
    let car = session.role == .carTemplateApplication
    let screen = UISceneConfiguration(name: car ? "car" : "flutter", sessionRole: session.role)
    screen.delegateClass = car ? CarSceneDelegate.self : SceneDelegate.self
    if car { screen.sceneClass = CPTemplateApplicationScene.self }
    return screen
  }
}

/// What a car's screen shows: the four lists of the library, what is in them, and what plays.
/// It is the same as with Android Auto, and comes from there (mobile/lib/car.dart).
@objc(CarSceneDelegate)
final class CarSceneDelegate: UIResponder, CPTemplateApplicationSceneDelegate, CPInterfaceControllerDelegate {
  private var car: CPInterfaceController?

  func templateApplicationScene(_ scene: CPTemplateApplicationScene, didConnect controller: CPInterfaceController) {
    NSLog("Rillune: the car's screen is there")
    car = controller
    controller.delegate = self
    let playing = CPNowPlayingTemplate.shared
    playing.updateNowPlayingButtons([
      CPNowPlayingShuffleButton { _ in Phone.shared.ask("do", "shuffle") { _ in } },
      CPNowPlayingRepeatButton { _ in Phone.shared.ask("do", "repeat") { _ in } },
    ])
    let wait = CPListTemplate(title: "Rillune", sections: [])
    wait.emptyViewTitleVariants = ["Rillune is starting"]
    controller.setRootTemplate(wait, animated: false, completion: nil)
    begin(40)
  }

  func templateApplicationScene(_ scene: CPTemplateApplicationScene, didDisconnectInterfaceController controller: CPInterfaceController) {
    car = nil
  }

  /// The player may still be starting: it was the car that woke it.
  private func begin(_ left: Int) {
    Phone.shared.ask("car", "") { [weak self] answer in
      guard let self = self, let car = self.car else { return }
      let entries = Entry.read(answer)
      if entries.isEmpty {
        if left > 0 { DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { self.begin(left - 1) } }
        return
      }
      let pictures = ["house.fill", "sparkles", "music.note.list", "iphone"]
      let tabs = entries.prefix(CPTabBarTemplate.maximumTabCount).enumerated().map { i, e -> CPListTemplate in
        let list = self.list(e)
        list.tabTitle = e.title
        list.tabImage = UIImage(systemName: i < pictures.count ? pictures[i] : "music.note")
        return list
      }
      car.setRootTemplate(CPTabBarTemplate(templates: Array(tabs)), animated: true, completion: nil)
      tabs.forEach(self.fill)
    }
  }

  private func list(_ e: Entry) -> CPListTemplate {
    let list = CPListTemplate(title: e.title, sections: [])
    list.userInfo = e.id
    list.emptyViewTitleVariants = ["Nothing here yet"]
    return list
  }

  /// What is in a list, read anew whenever it comes up.
  func templateWillAppear(_ template: CPTemplate, animated: Bool) {
    if let list = template as? CPListTemplate, !list.sections.isEmpty { fill(list) }
  }

  private func fill(_ list: CPListTemplate) {
    guard let id = list.userInfo as? String else { return }
    Phone.shared.ask("car", id) { [weak self] answer in
      guard let self = self else { return }
      let entries = Entry.read(answer).prefix(CPListTemplate.maximumItemCount)
      let items = entries.map { e -> CPListItem in
        let item = CPListItem(text: e.title, detailText: e.note.isEmpty ? nil : e.note, image: UIImage(systemName: "music.note"), accessoryImage: nil, accessoryType: e.plays ? .none : .disclosureIndicator)
        item.handler = { [weak self] _, done in
          guard let self = self else { return done() }
          e.plays ? self.play(e, done) : self.open(e, done)
        }
        Picture.load(e.art) { item.setImage($0) }
        return item
      }
      list.updateSections([CPListSection(items: Array(items))])
    }
  }

  private func open(_ e: Entry, _ done: @escaping () -> Void) {
    let next = list(e)
    fill(next)
    car?.pushTemplate(next, animated: true) { _, _ in done() } ?? done()
  }

  private func play(_ e: Entry, _ done: @escaping () -> Void) {
    Phone.shared.ask("car_play", e.id) { [weak self] answer in
      done()
      guard let car = self?.car else { return }
      if let why = answer as? String, !why.isEmpty {
        let ok = CPAlertAction(title: "OK", style: .default) { [weak car] _ in car?.dismissTemplate(animated: true, completion: nil) }
        car.presentTemplate(CPAlertTemplate(titleVariants: [why], actions: [ok]), animated: true, completion: nil)
      } else if car.topTemplate != CPNowPlayingTemplate.shared {
        car.pushTemplate(CPNowPlayingTemplate.shared, animated: true, completion: nil)
      }
    }
  }
}

/// A line on the car's screen.
struct Entry {
  let id, title, note, art: String
  let plays: Bool

  static func read(_ answer: Any?) -> [Entry] {
    ((answer as? [Any]) ?? []).compactMap { one in
      guard let m = one as? [String: Any], let id = m["id"] as? String else { return nil }
      return Entry(id: id, title: m["title"] as? String ?? "", note: m["note"] as? String ?? "", art: m["art"] as? String ?? "", plays: m["plays"] as? Bool ?? false)
    }
  }
}

/// Covers for the car, as small as it shows them.
private enum Picture {
  private static let kept: NSCache<NSString, UIImage> = {
    let kept = NSCache<NSString, UIImage>()
    // A few lists' worth. A long drive looks through more than that.
    kept.countLimit = 160
    return kept
  }()

  static func load(_ from: String, _ done: @escaping (UIImage) -> Void) {
    if let image = kept.object(forKey: from as NSString) { return done(image) }
    let small = { (data: Data?) in
      guard let data = data, let image = UIImage(data: data) else { return }
      let side = CPListItem.maximumImageSize
      let made = UIGraphicsImageRenderer(size: side).image { _ in image.draw(in: CGRect(origin: .zero, size: side)) }
      kept.setObject(made, forKey: from as NSString)
      DispatchQueue.main.async { done(made) }
    }
    if from.hasPrefix("/") {
      DispatchQueue.global(qos: .utility).async { small(FileManager.default.contents(atPath: from)) }
    } else if from.hasPrefix("https://"), let url = URL(string: from) {
      URLSession.shared.dataTask(with: url) { data, _, _ in small(data) }.resume()
    }
  }
}

/// What iOS does for the app: asked for by the Dart side.
final class Phone {
  static let shared = Phone()
  private var channel: FlutterMethodChannel?
  private let network = NWPathMonitor()
  private var last = ""
  private var started = false

  /// The folder the Files app shows as "On My iPhone, Rillune".
  static var documents: URL { FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0] }

  /// What can be fetched again does not go into the listener's backup. Covers stay in it: some
  /// are the listener's own.
  static func leaveOutOfBackup() {
    DispatchQueue.global(qos: .utility).async {
      let files = FileManager.default
      guard let home = files.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else { return }
      for name in ["audio-cache", "covers-square"] {
        var folder = home.appendingPathComponent("rillune", isDirectory: true).appendingPathComponent(name, isDirectory: true)
        try? files.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
      }
    }
  }

  /// Whether the Dart side is there to be asked.
  var ready: Bool { channel != nil && started }

  func attach(_ messenger: FlutterBinaryMessenger) {
    let first = channel == nil
    started = false
    let channel = FlutterMethodChannel(name: "rillune", binaryMessenger: messenger)
    self.channel = channel
    channel.setMethodCallHandler { [weak self] call, result in self?.answer(call.method, call.arguments, result) }
    // Dart may have begun before there was anybody to ask.
    DispatchQueue.main.async { channel.invokeMethod("hello", arguments: nil) }
    guard first else { return }
    network.pathUpdateHandler = { [weak self] path in
      let now = path.status != .satisfied ? "none" : path.isExpensive || path.isConstrained ? "other" : "wifi"
      DispatchQueue.main.async {
        guard let self = self, now != self.last else { return }
        self.last = now
        if self.started { self.channel?.invokeMethod("network", arguments: now) }
      }
    }
    network.start(queue: DispatchQueue(label: "app.rillune.network"))
  }

  /// What the app was opened for before Dart was there to hear it.
  private var first = ""
  func opened(_ what: String) {
    if started { channel?.invokeMethod("open", arguments: what) } else { first = what }
  }

  /// Something the Dart side is asked for, answered on the main thread. Nothing, as long as
  /// it has not started.
  func ask(_ what: String, _ with: String, _ done: @escaping (Any?) -> Void) {
    guard let channel = channel, started else { return done(nil) }
    channel.invokeMethod(what, arguments: with) { answer in
      done(answer is FlutterError || (answer as? NSObject) == FlutterMethodNotImplemented ? nil : answer)
    }
  }

  private var page: UIViewController? {
    let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
    var top = scenes.flatMap { $0.windows }.first { $0.isKeyWindow }?.rootViewController
    while let over = top?.presentedViewController { top = over }
    return top
  }

  private func share(_ what: Any) -> Bool {
    guard let page = page else { return false }
    let sheet = UIActivityViewController(activityItems: [what], applicationActivities: nil)
    // A tablet needs to know where it belongs.
    sheet.popoverPresentationController?.sourceView = page.view
    sheet.popoverPresentationController?.sourceRect = CGRect(x: page.view.bounds.midX, y: page.view.bounds.maxY - 60, width: 1, height: 1)
    page.present(sheet, animated: true)
    return true
  }

  private func answer(_ what: String, _ with: Any?, _ result: @escaping FlutterResult) {
    switch what {
    case "version":
      result(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "")
    case "start":
      started = true
      result(["wifi": last == "wifi", "folder": Phone.documents.path, "open": first])
      first = ""
    case "open":
      guard let link = with as? String, let url = URL(string: link) else { return result(false) }
      UIApplication.shared.open(url) { result($0) }
    case "share":
      result(share(with as? String ?? ""))
    case "share_file":
      // A file that has gone would open an empty sheet.
      guard let path = with as? String, FileManager.default.fileExists(atPath: path) else { return result(false) }
      result(share(URL(fileURLWithPath: path)))
    // Files are the app's own here, and so nobody has to be asked.
    case "music", "store", "scan":
      result(true)
    case "awake":
      UIApplication.shared.isIdleTimerDisabled = with as? Bool == true
      result(true)
    case "output":
      result(output())
    case "outputs":
      result(outputs())
    case "speak":
      // The DJ's words, in the phone's own voice, over the music the player has turned down.
      let words = AVSpeechUtterance(string: with as? String ?? "")
      // They are English, and a voice of another language reads them letter by letter.
      let here = AVSpeechSynthesisVoice.currentLanguageCode()
      words.voice = AVSpeechSynthesisVoice(language: here.hasPrefix("en") ? here : "en-US")
      voice.speak(words)
      result(true)
    case "volume", "multicast", "outside", "mix":
      // The volume is the system's alone, and there is nothing outside the app yet.
      result(true)
    default:
      result(FlutterMethodNotImplemented)
    }
  }

  private let voice = AVSpeechSynthesizer()

  private func output() -> [String: Any] {
    let session = AVAudioSession.sharedInstance()
    let port = session.currentRoute.outputs.first
    let volume = Double(session.outputVolume)
    switch port?.portType {
    case .some(.bluetoothA2DP), .some(.bluetoothLE), .some(.bluetoothHFP):
      return ["name": port?.portName ?? "", "note": "Bluetooth", "icon": "headphones", "volume": volume]
    case .some(.airPlay):
      return ["name": port?.portName ?? "", "note": "AirPlay", "icon": "headphones", "volume": volume]
    case .some(.headphones), .some(.usbAudio), .some(.lineOut), .some(.HDMI), .some(.displayPort), .some(.thunderbolt):
      return ["name": port?.portName ?? "", "note": "By cable", "icon": "headphones", "volume": volume]
    case .some(.carAudio):
      return ["name": port?.portName ?? "", "note": "In the car", "icon": "headphones", "volume": volume]
    default:
      let pad = UIDevice.current.userInterfaceIdiom == .pad
      return ["name": pad ? "This iPad" : "This iPhone", "note": "Its own speaker", "icon": "phone", "volume": volume]
    }
  }

  /// The system's list of AirPlay and Bluetooth outputs. It opens from a button of its own,
  /// which is pressed for the listener.
  private func outputs() -> Bool {
    guard let page = page else { return false }
    let picker = AVRoutePickerView(frame: .zero)
    page.view.addSubview(picker)
    let button = picker.subviews.compactMap { $0 as? UIButton }.first
    button?.sendActions(for: .touchUpInside)
    DispatchQueue.main.asyncAfter(deadline: .now() + 1) { picker.removeFromSuperview() }
    return button != nil
  }
}
