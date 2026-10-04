// LOCAL MODIFICATION (not produced by `tauri ios init`): writes outcomes on
// the device with llama.cpp, in-process. iOS cannot spawn the desktop's
// llama-helper sidecar, so this is its stand-in: it takes the sidecar's JSON
// `generate` request and answers with the sidecar's JSON response, and the
// Rust side (summary_engine::client) is otherwise unchanged.
//
// llama.cpp comes in as the dynamic `llama.framework` from upstream's
// xcframework (scripts/fetch-ios-llama-framework.sh), not as a crate: a
// static llama.cpp would carry a second copy of ggml into libapp.a next to
// the Whisper engine's (whisper-rs, or transcribe.cpp after its migration),
// and the duplicate symbols do not link. A dynamic framework keeps its ggml
// to itself.
//
// Created by name from tauri-plugin-recording-session (NSClassFromString), like
// SkjaldLiveActivityController, so that package does not depend on llama.
// The framework is built for iOS 16.4, which is also the app's deployment
// target (project.yml); the availability checks below cover the macOS harness.

import Foundation
import llama
#if os(iOS)
import UIKit
#endif

@objc(SkjaldLlamaGenerator)
final class SkjaldLlamaGenerator: NSObject {
  private struct Request: Decodable {
    let prompt: String
    let max_tokens: Int32?
    let context_size: UInt32?
    let model_path: String?
    let temperature: Float?
    let top_k: Int32?
    let top_p: Float?
    let presence_penalty: Float?
    let frequency_penalty: Float?
    let repeat_penalty: Float?
    let penalty_last_n: Int32?
    let stop_tokens: [String]?
  }

  private struct GenerateError: Error {
    let message: String
    init(_ message: String) { self.message = message }
  }

  /// Prompt tokens decoded per llama_decode call. The sidecar decodes the whole
  /// prompt at once with n_batch = n_ctx; on a phone that compute buffer is
  /// the difference between fitting and being killed by jetsam.
  private static let promptChunk: Int32 = 512

  /// Cancelled request ids. Per request, so a cancel that arrives before its
  /// `generate` starts still applies, and one never stops a different request.
  private static let cancelLock = NSLock()
  private static var cancelled = Set<String>()
  /// One generation at a time: each loads its own copy of the model, and two
  /// resident at once is enough for iOS to kill the app.
  private static let runLock = NSLock()
  private static let backendOnce: Void = { llama_backend_init() }()

  /// Stops the `generate` with this id at its next token (or before it starts).
  @objc static func cancel(_ id: String) {
    cancelLock.lock()
    cancelled.insert(id)
    cancelLock.unlock()
  }

  private static func isCancelled(_ id: String) -> Bool {
    cancelLock.lock()
    defer { cancelLock.unlock() }
    return cancelled.contains(id)
  }

  /// Blocking. `requestJSON` is the sidecar's `{"type":"generate",...}`; the
  /// result is `{"type":"response","text":...,"error":...}`. `id` names the
  /// request for `cancel`.
  @objc static func generate(_ requestJSON: String, id: String) -> String {
    runLock.lock()
    defer {
      runLock.unlock()
      cancelLock.lock()
      cancelled.remove(id)
      cancelLock.unlock()
    }

    let reply: [String: Any]
    do {
      guard #available(iOS 16.4, macOS 13.3, *) else {
        throw GenerateError("On-device outcomes need iOS 16.4 or later")
      }
      let request = try JSONDecoder().decode(Request.self, from: Data(requestJSON.utf8))
      reply = ["type": "response", "text": try run(request, id: id), "error": NSNull()]
    } catch let error as GenerateError {
      reply = ["type": "response", "text": "", "error": error.message]
    } catch {
      reply = ["type": "response", "text": "", "error": "Invalid request: \(error.localizedDescription)"]
    }
    let data = (try? JSONSerialization.data(withJSONObject: reply)) ?? Data()
    return String(decoding: data, as: UTF8.self)
  }

  @available(iOS 16.4, macOS 13.3, *)
  private static func run(_ request: Request, id: String) throws -> String {
    _ = backendOnce
    // Cancelled while queued behind another generation: do not load the model.
    if isCancelled(id) { throw GenerateError("Generation cancelled") }
    guard let modelPath = request.model_path else { throw GenerateError("No model path in the request") }
    let maxTokens = max(1, request.max_tokens ?? 4096)
    // Before the model is loaded: backstop for a caller that ignores the iOS chunk size: tokenizing and decoding a huge prompt
    // in this process is what the system kills for memory. 4 bytes a token is a generous floor.
    if request.prompt.utf8.count > 64_000 {
      throw GenerateError("The transcript is too long for the on-device model (\(request.prompt.utf8.count / 1000) kB)")
    }

    try waitForForeground(id)

    var modelParams = llama_model_default_params()
    #if os(iOS) && !targetEnvironment(simulator)
    modelParams.n_gpu_layers = 99  // every layer on Metal
    #else
    modelParams.n_gpu_layers = 0  // Simulator, and the macOS test harness (Intel Metal is unreliable)
    #endif
    guard let model = llama_model_load_from_file(modelPath, modelParams) else {
      throw GenerateError("Unable to load the model at \(modelPath)")
    }
    defer { llama_model_free(model) }
    guard let vocab = llama_model_get_vocab(model) else { throw GenerateError("The model has no vocabulary") }

    var tokens = try tokenize(vocab, request.prompt)
    if tokens.isEmpty { throw GenerateError("The prompt is empty") }

    // Size the context to this request rather than the model's 32k: the KV
    // cache for an unused 32k window is most of a phone's memory budget.
    let wanted = UInt32(tokens.count) + UInt32(maxTokens) + 8
    let nCtx = min(request.context_size ?? wanted, wanted)
    // A request context smaller than prompt + max_tokens shortens the output
    // rather than failing mid-way and losing what was written.
    let tokenBudget = Int32(nCtx) - Int32(tokens.count) - 8
    if UInt32(tokens.count) >= nCtx || tokenBudget < 1 {
      throw GenerateError("The transcript is too long for this model (\(tokens.count) tokens)")
    }
    // With every layer on Metal the CPU only feeds the GPU: two threads are enough, and the
    // rest stay free for the UI. (CPU-only runs, Simulator and the Mac harness, keep half the cores.)
    let threads: Int32 = modelParams.n_gpu_layers > 0
      ? 2
      : Int32(max(1, ProcessInfo.processInfo.activeProcessorCount / 2))
    var ctxParams = llama_context_default_params()
    ctxParams.n_ctx = nCtx
    ctxParams.n_batch = UInt32(promptChunk)
    ctxParams.n_ubatch = UInt32(promptChunk)
    ctxParams.n_threads = threads
    ctxParams.n_threads_batch = threads
    guard let ctx = llama_init_from_model(model, ctxParams) else {
      throw GenerateError("Unable to create the llama context (n_ctx \(nCtx))")
    }
    defer { llama_free(ctx) }

    // Prompt, in chunks; positions are tracked by llama_decode.
    var start = 0
    while start < tokens.count {
      if isCancelled(id) { throw GenerateError("Generation cancelled") }
      try waitForForeground(id)
      let count = min(Int(promptChunk), tokens.count - start)
      let status = tokens.withUnsafeMutableBufferPointer { buffer in
        llama_decode(ctx, llama_batch_get_one(buffer.baseAddress! + start, Int32(count)))
      }
      if status != 0 { throw GenerateError("llama_decode() failed on the prompt (\(status))") }
      start += count
      // Back-to-back 512-token batches keep the GPU busy end to end, and the compositor draws
      // on the same GPU: a short gap per chunk keeps the app and the phone responsive.
      usleep(40_000)
    }

    let sampler = makeSampler(request, vocab: vocab)
    defer { llama_sampler_free(sampler) }

    let stopTokens = request.stop_tokens ?? []
    var bytes: [UInt8] = []
    var output = ""
    var generated: Int32 = 0
    var piece = [CChar](repeating: 0, count: 64)

    while generated < min(maxTokens, tokenBudget) {
      if isCancelled(id) { throw GenerateError("Generation cancelled") }
      try waitForForeground(id)
      var token = llama_sampler_sample(sampler, ctx, -1)
      if llama_vocab_is_eog(vocab, token) { break }

      var n = llama_token_to_piece(vocab, token, &piece, Int32(piece.count), 0, true)
      if n < 0 {
        piece = [CChar](repeating: 0, count: Int(-n))
        n = llama_token_to_piece(vocab, token, &piece, Int32(piece.count), 0, true)
      }
      if n > 0 { bytes.append(contentsOf: piece[0..<Int(n)].map { UInt8(bitPattern: $0) }) }
      output = String(decoding: bytes, as: UTF8.self)

      if let stop = stopTokens.first(where: { !$0.isEmpty && output.contains($0) }) {
        output = output.replacingOccurrences(of: stop, with: "")
        while output.last?.isWhitespace == true { output.removeLast() }
        return output
      }

      generated += 1
      usleep(3_000)  // lets the UI's frames through between tokens
      let status = withUnsafeMutablePointer(to: &token) { pointer in
        llama_decode(ctx, llama_batch_get_one(pointer, 1))
      }
      if status != 0 { throw GenerateError("llama_decode() failed while generating (\(status))") }
    }
    return output
  }

  /// Holds off while the app is in the background (see SkjaldForegroundGate); cancel still works.
  private static func waitForForeground(_ id: String) throws {
    while !SkjaldForegroundGate.shared.isActive {
      if isCancelled(id) { throw GenerateError("Generation cancelled") }
      usleep(300_000)
    }
  }

  @available(iOS 16.4, macOS 13.3, *)
  private static func tokenize(_ vocab: OpaquePointer, _ text: String) throws -> [llama_token] {
    let utf8Count = Int32(text.utf8.count)
    var tokens = [llama_token](repeating: 0, count: Int(utf8Count) + 8)
    var n = llama_tokenize(vocab, text, utf8Count, &tokens, Int32(tokens.count), true, true)
    if n < 0 {
      if n == Int32.min { throw GenerateError("The prompt is too long to tokenize") }
      tokens = [llama_token](repeating: 0, count: Int(-n))
      n = llama_tokenize(vocab, text, utf8Count, &tokens, Int32(tokens.count), true, true)
    }
    if n < 0 { throw GenerateError("Failed to tokenize the prompt") }
    return Array(tokens[0..<Int(n)])
  }

  /// The sidecar's sampler chain and its parameter sanitising, unchanged.
  @available(iOS 16.4, macOS 13.3, *)
  private static func makeSampler(_ r: Request, vocab: OpaquePointer) -> UnsafeMutablePointer<llama_sampler> {
    func finite(_ v: Float?, _ fallback: Float) -> Float {
      guard let v = v, v.isFinite else { return fallback }
      return v
    }
    let temperature = max(0, finite(r.temperature ?? 1.0, 0))
    let topK = max(1, r.top_k ?? 64)
    let rawTopP = finite(r.top_p ?? 0.95, 1)
    let topP = rawTopP > 0 && rawTopP <= 1 ? rawTopP : 1
    let presence = max(0, finite(r.presence_penalty ?? 0, 0))
    let frequency = max(0, finite(r.frequency_penalty ?? 0, 0))
    let rawRepeat = finite(r.repeat_penalty ?? 1, 1)
    let repeatPenalty = rawRepeat > 0 ? rawRepeat : 1
    let lastN = max(0, r.penalty_last_n ?? 0)
    let usesPenalties = lastN > 0 && (presence > 0 || frequency > 0 || abs(repeatPenalty - 1) > .ulpOfOne)

    let chain = llama_sampler_chain_init(llama_sampler_chain_default_params())!
    if usesPenalties {
      llama_sampler_chain_add(chain, llama_sampler_init_penalties(llama_vocab_n_tokens(vocab), lastN, repeatPenalty, frequency, presence))
    }
    if temperature <= 0 {
      llama_sampler_chain_add(chain, llama_sampler_init_greedy())
    } else {
      llama_sampler_chain_add(chain, llama_sampler_init_top_k(topK))
      llama_sampler_chain_add(chain, llama_sampler_init_top_p(topP, 1))
      llama_sampler_chain_add(chain, llama_sampler_init_temp(temperature))
      llama_sampler_chain_add(chain, llama_sampler_init_dist(UInt32(truncatingIfNeeded: Int(Date().timeIntervalSince1970 * 1000))))
    }
    return chain
  }
}

/// Whether the app is in front. iOS does not let a backgrounded app submit GPU work, and every
/// layer of the model runs on Metal, so the generator waits here instead of decoding. The crash
/// logs of 2 Oct show the writer model running while the app was in the background.
final class SkjaldForegroundGate {
  static let shared = SkjaldForegroundGate()
  private let lock = NSLock()
  private var active = true

  private init() {
    #if os(iOS)
    let center = NotificationCenter.default
    center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: nil) { [weak self] _ in
      self?.set(false)
    }
    center.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: nil) { [weak self] _ in
      self?.set(true)
    }
    DispatchQueue.main.async { [weak self] in
      self?.set(UIApplication.shared.applicationState != .background)
    }
    #endif
  }

  private func set(_ value: Bool) {
    lock.lock()
    active = value
    lock.unlock()
  }

  var isActive: Bool {
    lock.lock()
    defer { lock.unlock() }
    return active
  }
}
