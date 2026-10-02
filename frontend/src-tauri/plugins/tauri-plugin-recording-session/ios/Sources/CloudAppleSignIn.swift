import AuthenticationServices
import Foundation
import UIKit

/// Sign in with Apple for Skjald Cloud: the native sheet, asking for the email only (no name), with
/// a fresh random nonce per request. The request carries `sha256(rawNonce)`; the service checks
/// Apple's identity token against it. Returns the identity token (a JWT), the raw nonce and Apple's authorization code (nil if Apple sent none).
///
/// Needs the `com.apple.developer.applesignin` entitlement, which a free Personal Team cannot
/// have (see `SkjaldCapabilities` and docs/DEVICE_TESTING.md section 11). Without it this fails
/// with `notAvailable` and nothing else in the app is affected.
final class SkjaldAppleSignIn: NSObject, ASAuthorizationControllerDelegate, ASAuthorizationControllerPresentationContextProviding {
  enum Failure: Error {
    case cancelled
    case notAvailable
    case other(String)
    var message: String {
      switch self {
      case .cancelled: return "Sign in was cancelled"
      case .notAvailable: return "Sign in with Apple is not available in this build"
      case .other(let m): return m
      }
    }
    var code: String {
      switch self {
      case .cancelled: return "cancelled"
      case .notAvailable: return "not_available"
      case .other: return "failed"
      }
    }
  }

  /// One flow at a time; held here so the controller is not released mid-sheet. Main thread.
  private static var current: SkjaldAppleSignIn?

  private var rawNonce = ""
  private var completion: ((Result<(identityToken: String, rawNonce: String, authorizationCode: String?), Failure>) -> Void)?

  /// Starts the sheet. Call on the main thread.
  static func run(_ completion: @escaping (Result<(identityToken: String, rawNonce: String, authorizationCode: String?), Failure>) -> Void) {
    guard SkjaldCapabilities.current.appleSignIn else { return completion(.failure(.notAvailable)) }
    if current != nil { return completion(.failure(.other("Sign in is already in progress"))) }
    let flow = SkjaldAppleSignIn()
    do { flow.rawNonce = try SkjaldCloudLogic.randomNonce() } catch { return completion(.failure(.other("\(error.localizedDescription)"))) }
    flow.completion = completion
    current = flow
    let request = ASAuthorizationAppleIDProvider().createRequest()
    request.requestedScopes = [.email]
    request.nonce = SkjaldCloudLogic.sha256Hex(flow.rawNonce)
    let controller = ASAuthorizationController(authorizationRequests: [request])
    controller.delegate = flow
    controller.presentationContextProvider = flow
    controller.performRequests()
  }

  private func finish(_ result: Result<(identityToken: String, rawNonce: String, authorizationCode: String?), Failure>) {
    let done = completion
    completion = nil
    SkjaldAppleSignIn.current = nil
    done?(result)
  }

  func authorizationController(controller: ASAuthorizationController, didCompleteWithAuthorization authorization: ASAuthorization) {
    guard let credential = authorization.credential as? ASAuthorizationAppleIDCredential,
      let tokenData = credential.identityToken, let token = String(data: tokenData, encoding: .utf8)
    else { return finish(.failure(.other("Apple did not return an identity token"))) }
    // Single use, valid about five minutes: the service swaps it for a refresh token so deleting the account can revoke the grant.
    let code = credential.authorizationCode.flatMap { String(data: $0, encoding: .utf8) }
    finish(.success((token, rawNonce, code)))
  }

  func authorizationController(controller: ASAuthorizationController, didCompleteWithError error: Error) {
    let ns = error as NSError
    guard ns.domain == ASAuthorizationError.errorDomain, let code = ASAuthorizationError.Code(rawValue: ns.code) else {
      return finish(.failure(.other(error.localizedDescription)))
    }
    switch code {
    case .canceled: finish(.failure(.cancelled))
    // 1000 is what iOS reports when the app has no applesignin entitlement, and also when the
    // device has no Apple ID: say the first, it is the one the build owner can fix.
    case .unknown: finish(.failure(.notAvailable))
    default: finish(.failure(.other(error.localizedDescription)))
    }
  }

  func presentationAnchor(for controller: ASAuthorizationController) -> ASPresentationAnchor {
    let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
    return scenes.flatMap { $0.windows }.first(where: { $0.isKeyWindow }) ?? scenes.first?.windows.first ?? ASPresentationAnchor()
  }
}
