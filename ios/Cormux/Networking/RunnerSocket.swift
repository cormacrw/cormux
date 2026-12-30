import Foundation

/// One WebSocket to the runner: `/v1/ws`. It decodes off the main actor and hands messages on
/// as a stream that ends, with the error, when the connection does.
final class RunnerSocket: @unchecked Sendable {
    private let task: URLSessionWebSocketTask

    init(request: URLRequest, session: URLSession = RunnerAPI.defaultSession) {
        task = session.webSocketTask(with: request)
        // A thread event carries a whole tool call's output; the default 1 MB is too tight.
        task.maximumMessageSize = 16 * 1024 * 1024
    }

    /// Messages until the connection closes. A 401 at the handshake throws `unauthorized`.
    func messages() -> AsyncThrowingStream<ServerMessage, Error> {
        let task = task
        return AsyncThrowingStream { continuation in
            let reader = Task {
                task.resume()
                let decoder = JSONDecoder()
                do {
                    while !Task.isCancelled {
                        let message = try await task.receive()
                        let data: Data
                        switch message {
                        case .string(let text): data = Data(text.utf8)
                        case .data(let bytes): data = bytes
                        @unknown default: continue
                        }
                        // One frame this build can't read isn't a reason to drop the connection.
                        if let decoded = try? decoder.decode(ServerMessage.self, from: data) {
                            continuation.yield(decoded)
                        }
                    }
                    continuation.finish()
                } catch {
                    if (task.response as? HTTPURLResponse)?.statusCode == 401 {
                        continuation.finish(throwing: RunnerError.unauthorized)
                    } else {
                        continuation.finish(throwing: RunnerError.unreachable(error.localizedDescription))
                    }
                }
            }
            continuation.onTermination = { _ in
                reader.cancel()
                task.cancel(with: .goingAway, reason: nil)
            }
        }
    }

    func subscribe(threadId: String) {
        send(["type": "subscribe", "threadId": threadId])
    }

    func unsubscribe(threadId: String) {
        send(["type": "unsubscribe", "threadId": threadId])
    }

    private func send(_ message: [String: String]) {
        guard let data = try? JSONSerialization.data(withJSONObject: message),
              let text = String(data: data, encoding: .utf8)
        else { return }
        task.send(.string(text)) { _ in }
    }

    /// True when the runner answers a ping in time: how a connection that looks open is checked
    /// after the app comes back or the network changes.
    func isAlive(within seconds: TimeInterval = 4) async -> Bool {
        let task = task
        return await withCheckedContinuation { continuation in
            let answered = Once()
            task.sendPing { error in
                if answered.claim() { continuation.resume(returning: error == nil) }
            }
            DispatchQueue.global().asyncAfter(deadline: .now() + seconds) {
                if answered.claim() { continuation.resume(returning: false) }
            }
        }
    }

    func close() {
        task.cancel(with: .goingAway, reason: nil)
    }
}

/// Lets exactly one of two racing callbacks through.
private final class Once: @unchecked Sendable {
    private let lock = NSLock()
    private var claimed = false

    func claim() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        if claimed { return false }
        claimed = true
        return true
    }
}
