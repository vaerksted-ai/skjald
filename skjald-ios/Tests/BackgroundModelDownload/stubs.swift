import Foundation
enum SkjaldError: Error { case Failed(message: String) }
protocol ModelFileDownloader: AnyObject, Sendable {
    func download(key: String, url: String, dest: String, expectedBytes: UInt64) async throws
    func received(key: String) -> UInt64
    func cancel(key: String)
}
func modelSetFileDownloader(downloader: ModelFileDownloader?) {}
