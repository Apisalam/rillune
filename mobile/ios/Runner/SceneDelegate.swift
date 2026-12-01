import Flutter
import UIKit

/// The phone's screen. The engine is there already: a car may have started it.
class SceneDelegate: FlutterSceneDelegate {
  override func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options connectionOptions: UIScene.ConnectionOptions) {
    if let scene = scene as? UIWindowScene {
      AppDelegate.engine.viewController = nil
      let window = UIWindow(windowScene: scene)
      window.rootViewController = FlutterViewController(engine: AppDelegate.engine, nibName: nil, bundle: nil)
      self.window = window
      window.makeKeyAndVisible()
    }
    super.scene(scene, willConnectTo: session, options: connectionOptions)
  }
}
