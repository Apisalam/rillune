import Foundation
import Testing

@testable import Runner

/// What the package has to say of itself, and what the car's lines are read from. Run by
/// `xcodebuild test` on a Mac (.github/workflows/apple.yml), inside the app in the simulator.
struct RunnerTests {

  @Test func theAppMayPlayInTheBackgroundAndIsFoundByItsAddress() {
    let info = Bundle.main.infoDictionary ?? [:]
    #expect((info["UIBackgroundModes"] as? [String])?.contains("audio") == true)
    let kinds = (info["CFBundleURLTypes"] as? [[String: Any]] ?? []).flatMap { $0["CFBundleURLSchemes"] as? [String] ?? [] }
    #expect(kinds.contains("rillune"))
  }

  @Test func theAppCarriesItsPrivacyManifest() throws {
    let file = try #require(Bundle.main.url(forResource: "PrivacyInfo", withExtension: "xcprivacy"))
    let told = try PropertyListSerialization.propertyList(from: Data(contentsOf: file), options: [], format: nil) as? [String: Any]
    #expect(told?["NSPrivacyTracking"] as? Bool == false)
    #expect((told?["NSPrivacyAccessedAPITypes"] as? [Any])?.isEmpty == false)
  }

  @Test func aCarsLineNeedsAnIdAndATitleAndNothingElse() {
    let lines = Entry.read([
      ["id": "[\"home\"]", "title": "Home"] as [String: Any],
      ["id": "1", "title": "A song", "note": "Somebody", "art": "/a.jpg", "plays": true] as [String: Any],
      ["title": "Nothing to play it by"] as [String: Any],
      "not a line",
    ] as [Any])
    #expect(lines.map(\.title) == ["Home", "A song"])
    #expect(lines.map(\.plays) == [false, true])
    #expect(Entry.read(nil).isEmpty)
  }
}
