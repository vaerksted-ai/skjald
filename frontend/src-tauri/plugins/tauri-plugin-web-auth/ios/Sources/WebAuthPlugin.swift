import AuthenticationServices
import Tauri
import UIKit

struct OpenUrlArgs: Decodable {
  let url: String
}

struct AuthenticateArgs: Decodable {
  let url: String
  let callbackUrlScheme: String
}

/// iOS-only: opens URLs via `UIApplication` and runs OAuth flows via
/// `ASWebAuthenticationSession`. `session` is held as a property (rather than
/// a local variable) so it stays retained for the flow's lifetime -- an
/// `ASWebAuthenticationSession` that's deallocated mid-flow is silently
/// cancelled and never calls its completion handler.
class WebAuthPlugin: Plugin, ASWebAuthenticationPresentationContextProviding {
  private var session: ASWebAuthenticationSession?

  @objc public func openUrl(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(OpenUrlArgs.self)
    guard let url = URL(string: args.url) else {
      invoke.reject("Invalid URL: \(args.url)")
      return
    }

    DispatchQueue.main.async {
      UIApplication.shared.open(url, options: [:]) { success in
        if success {
          invoke.resolve([:])
        } else {
          invoke.reject("System refused to open URL: \(args.url)")
        }
      }
    }
  }

  @objc public func authenticate(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(AuthenticateArgs.self)
    guard let url = URL(string: args.url) else {
      invoke.reject("Invalid authorization URL: \(args.url)")
      return
    }

    DispatchQueue.main.async {
      let session = ASWebAuthenticationSession(
        url: url,
        callbackURLScheme: args.callbackUrlScheme
      ) { [weak self] callbackURL, error in
        self?.session = nil

        if let error = error {
          invoke.reject(error.localizedDescription)
          return
        }
        guard let callbackURL = callbackURL else {
          invoke.reject("Sign-in finished without a callback URL")
          return
        }
        invoke.resolve(["url": callbackURL.absoluteString])
      }
      session.presentationContextProvider = self
      // Reuse an existing signed-in Safari session when there is one, rather
      // than forcing a fresh login every time.
      session.prefersEphemeralWebBrowserSession = false
      self.session = session
      session.start()
    }
  }

  func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
    return self.manager.viewController?.view.window ?? ASPresentationAnchor()
  }
}

@_cdecl("init_plugin_web_auth")
func initPlugin() -> Plugin {
  return WebAuthPlugin()
}
