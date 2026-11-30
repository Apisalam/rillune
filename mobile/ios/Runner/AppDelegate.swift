import AVFoundation
import AVKit
import Flutter
import Network
import UIKit

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate {
  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }

  func didInitializeImplicitFlutterEngine(_ engineBridge: FlutterImplicitEngineBridge) {
    GeneratedPluginRegistrant.register(with: engineBridge.pluginRegistry)
    Phone.shared.attach(engineBridge.applicationRegistrar.messenger())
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
      result(["wifi": last == "wifi", "folder": Phone.documents.path, "open": ""])
    case "open":
      guard let link = with as? String, let url = URL(string: link) else { return result(false) }
      UIApplication.shared.open(url) { result($0) }
    case "share":
      result(share(with as? String ?? ""))
    case "share_file":
      result(share(URL(fileURLWithPath: with as? String ?? "")))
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
    case "volume", "multicast", "outside", "mix":
      // The volume is the system's alone, and there is nothing outside the app yet.
      result(true)
    default:
      result(FlutterMethodNotImplemented)
    }
  }

  private func output() -> [String: Any] {
    let session = AVAudioSession.sharedInstance()
    let port = session.currentRoute.outputs.first
    let volume = Double(session.outputVolume)
    switch port?.portType {
    case .some(.bluetoothA2DP), .some(.bluetoothLE), .some(.bluetoothHFP):
      return ["name": port?.portName ?? "", "note": "Bluetooth", "icon": "headphones", "volume": volume]
    case .some(.airPlay):
      return ["name": port?.portName ?? "", "note": "AirPlay", "icon": "headphones", "volume": volume]
    case .some(.headphones), .some(.usbAudio):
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
