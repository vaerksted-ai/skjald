import StoreKit
import StoreKitTest
import XCTest

/// Whether StoreKit's local test session works at all in this environment, with a minimal configuration.
final class StoreKitEnvironmentTests: XCTestCase {
    func testAMinimalConfigurationLoads() async throws {
        let session = try SKTestSession(configurationFileNamed: "Minimal")
        session.disableDialogs = true
        let products = try await Product.products(for: ["test.consumable"])
        XCTAssertEqual(products.count, 1, "the test session exposes its products")
        _ = session
    }
}
