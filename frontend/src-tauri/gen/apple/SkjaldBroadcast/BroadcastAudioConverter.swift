import AVFoundation
import CoreMedia

/// Turns ReplayKit's `.audioApp` sample buffers (whatever the other app plays: usually 44.1 or
/// 48 kHz, Float32 or Int16, stereo, interleaved or not) into 16 kHz mono Int16, the one format
/// the ring carries. AVAudioConverter does the downmix and the resample, with its own
/// anti-aliasing filter, so the app side does no format work at all.
///
/// Keeps one converter for as long as the source format stays the same, which is what keeps the
/// resampler's filter state continuous between buffers. A format change rebuilds it.
final class BroadcastAudioConverter {
  private let outFormat = AVAudioFormat(
    commonFormat: .pcmFormatInt16, sampleRate: 16_000, channels: 1, interleaved: true)!
  private var converter: AVAudioConverter?
  private var sourceDescription: AudioStreamBasicDescription?

  /// 16 kHz mono samples for one buffer, or nil if it could not be read (the handler then treats
  /// the span as silence rather than stopping the broadcast).
  func convert(_ sampleBuffer: CMSampleBuffer) -> [Int16]? {
    guard CMSampleBufferDataIsReady(sampleBuffer),
      let formatDescription = CMSampleBufferGetFormatDescription(sampleBuffer),
      let asbdPointer = CMAudioFormatDescriptionGetStreamBasicDescription(formatDescription)
    else { return nil }
    var asbd = asbdPointer.pointee
    let frames = AVAudioFrameCount(CMSampleBufferGetNumSamples(sampleBuffer))
    guard frames > 0, let inFormat = AVAudioFormat(streamDescription: &asbd) else { return nil }

    if converter == nil || !Self.same(sourceDescription, asbd) {
      converter = AVAudioConverter(from: inFormat, to: outFormat)
      sourceDescription = asbd
    }
    guard let converter,
      let input = AVAudioPCMBuffer(pcmFormat: inFormat, frameCapacity: frames)
    else { return nil }
    input.frameLength = frames
    let copied = CMSampleBufferCopyPCMDataIntoAudioBufferList(
      sampleBuffer, at: 0, frameCount: Int32(frames), into: input.mutableAudioBufferList)
    guard copied == noErr else { return nil }

    let ratio = outFormat.sampleRate / inFormat.sampleRate
    let capacity = AVAudioFrameCount(Double(frames) * ratio) + 64
    guard let output = AVAudioPCMBuffer(pcmFormat: outFormat, frameCapacity: capacity) else { return nil }

    var consumed = false
    var error: NSError?
    let status = converter.convert(to: output, error: &error) { _, inputStatus in
      if consumed {
        inputStatus.pointee = .noDataNow
        return nil
      }
      consumed = true
      inputStatus.pointee = .haveData
      return input
    }
    guard status != .error, error == nil, let channel = output.int16ChannelData else { return nil }
    return Array(UnsafeBufferPointer(start: channel[0], count: Int(output.frameLength)))
  }

  private static func same(_ a: AudioStreamBasicDescription?, _ b: AudioStreamBasicDescription) -> Bool {
    guard let a else { return false }
    return a.mSampleRate == b.mSampleRate && a.mFormatID == b.mFormatID && a.mFormatFlags == b.mFormatFlags
      && a.mChannelsPerFrame == b.mChannelsPerFrame && a.mBitsPerChannel == b.mBitsPerChannel
  }
}
