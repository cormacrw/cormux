import Foundation

enum RunnerError: Error, Equatable, LocalizedError {
    /// The request never got an answer: the Mac is asleep, off the tailnet, or Cormux is closed.
    case unreachable(String)
    /// 401: this phone's token is no longer accepted.
    case unauthorized
    /// The runner answered with an error of its own, `{ kind, message }`.
    case rejected(status: Int, kind: String?, message: String)
    case unreadable(String)

    var errorDescription: String? {
        switch self {
        case .unreachable: return "Your Mac can't be reached."
        case .unauthorized: return "This phone isn't paired with Cormux any more."
        case .rejected(_, _, let message): return message
        case .unreadable(let what): return "Cormux sent something this app can't read (\(what))."
        }
    }
}

/// Every route of the runner, as `product/features/30-remote-runner.md` lists them. Stateless:
/// it is handed where the runner is and the token, and decodes off the caller's actor.
struct RunnerAPI: Sendable {
    var endpoint: Endpoint
    var token: String?
    var session: URLSession = RunnerAPI.defaultSession

    static let defaultSession: URLSession = {
        let config = URLSessionConfiguration.default
        config.timeoutIntervalForRequest = 20
        config.waitsForConnectivity = false
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        config.urlCache = nil
        return URLSession(configuration: config)
    }()

    // MARK: Requests

    func request(
        _ method: String,
        _ path: String,
        query: [URLQueryItem] = [],
        body: Data? = nil,
        timeout: TimeInterval? = nil
    ) throws -> URLRequest {
        var request = try authorized(path, query: query)
        request.httpMethod = method
        if let timeout { request.timeoutInterval = timeout }
        if let body {
            request.httpBody = body
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        return request
    }

    /// A request for a path on the runner, carrying the token when there is one.
    private func authorized(_ path: String, scheme: String = "http", query: [URLQueryItem] = []) throws -> URLRequest {
        guard let url = endpoint.url(path, scheme: scheme, query: query) else {
            throw RunnerError.unreachable("The Mac's address isn't one this app can use.")
        }
        var request = URLRequest(url: url)
        if let token { request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        return request
    }

    func data(for request: URLRequest) async throws -> Data {
        let data: Data
        let response: URLResponse
        do {
            (data, response) = try await session.data(for: request)
        } catch is CancellationError {
            throw CancellationError()
        } catch let error as URLError where error.code == .cancelled {
            throw CancellationError()
        } catch {
            throw RunnerError.unreachable(error.localizedDescription)
        }
        guard let http = response as? HTTPURLResponse else {
            throw RunnerError.unreadable("no HTTP response")
        }
        switch http.statusCode {
        case 200..<300:
            return data
        case 401:
            throw RunnerError.unauthorized
        default:
            let body = try? JSONDecoder().decode(ApiErrorBody.self, from: data)
            throw RunnerError.rejected(
                status: http.statusCode,
                kind: body?.kind,
                message: body?.message ?? "Cormux answered with an error (\(http.statusCode))."
            )
        }
    }

    private func get<T: Decodable>(_ path: String, query: [URLQueryItem] = [], timeout: TimeInterval? = nil) async throws -> T {
        try Self.decode(await data(for: request("GET", path, query: query, timeout: timeout)))
    }

    private func post<T: Decodable>(_ path: String, json: Any, timeout: TimeInterval? = nil) async throws -> T {
        let body = try JSONSerialization.data(withJSONObject: json)
        return try Self.decode(await data(for: request("POST", path, body: body, timeout: timeout)))
    }

    private func post<B: Encodable, T: Decodable>(_ path: String, body: B, timeout: TimeInterval? = nil) async throws -> T {
        let body = try JSONEncoder().encode(body)
        return try Self.decode(await data(for: request("POST", path, body: body, timeout: timeout)))
    }

    static func decode<T: Decodable>(_ data: Data) throws -> T {
        do {
            return try JSONDecoder().decode(T.self, from: data)
        } catch {
            throw RunnerError.unreadable(String(describing: T.self))
        }
    }

    /// A reply with nothing in it worth reading (`null`).
    private struct Ignored: Decodable {
        init(from decoder: Decoder) throws {}
    }

    // MARK: Routes

    /// Open to anything that can reach the port, so it tells "asleep" from "not paired".
    func health() async throws -> Health {
        try await get("/v1/health", timeout: 6)
    }

    func pair(code: String, deviceName: String) async throws -> Paired {
        try await post("/v1/pair", json: ["code": code, "deviceName": deviceName])
    }

    func snapshot() async throws -> Snapshot {
        try await get("/v1/snapshot")
    }

    func snapshotData() async throws -> Data {
        try await data(for: request("GET", "/v1/snapshot"))
    }

    func engines() async throws -> [EngineStatus] {
        let list: LossyArray<EngineStatus> = try await get("/v1/engines")
        return list.elements
    }

    func models(engine: String?) async throws -> ThreadModels {
        try await get("/v1/engines/models", query: engine.map { [URLQueryItem(name: "engine", value: $0)] } ?? [])
    }

    /// Skills a new thread off `repoId` on `engine` will have. A Mac from before this route
    /// answers 404, which the picker treats as none.
    func repoSkills(repoId: String, engine: String?) async throws -> [Skill] {
        let query = engine.map { [URLQueryItem(name: "engine", value: $0)] } ?? []
        let list: LossyArray<Skill> = try await get("/v1/repos/\(Self.segment(repoId))/skills", query: query)
        return list.elements
    }

    func threadSkills(threadId: String) async throws -> [Skill] {
        let list: LossyArray<Skill> = try await get("/v1/threads/\(Self.segment(threadId))/skills")
        return list.elements
    }

    func createThread(_ input: CreateWorkspaceInput) async throws -> CreatedThread {
        try await post("/v1/threads", body: input, timeout: 120)
    }

    func events(threadId: String, afterSeq: Int? = nil, beforeSeq: Int? = nil, limit: Int? = nil) async throws -> TranscriptPage {
        var query: [URLQueryItem] = []
        if let afterSeq { query.append(URLQueryItem(name: "afterSeq", value: String(afterSeq))) }
        if let beforeSeq { query.append(URLQueryItem(name: "beforeSeq", value: String(beforeSeq))) }
        if let limit { query.append(URLQueryItem(name: "limit", value: String(limit))) }
        return try await get("/v1/threads/\(Self.segment(threadId))/events", query: query)
    }

    @discardableResult
    func sendPrompt(threadId: String, text: String, attachments: [PromptAttachment]) async throws -> SentMessage? {
        struct Body: Encodable {
            var text: String
            var attachments: [PromptAttachment]
        }
        let sent: SentMessage? = try await post(
            "/v1/threads/\(Self.segment(threadId))/prompt",
            body: Body(text: text, attachments: attachments),
            timeout: 120
        )
        return sent
    }

    func stop(threadId: String) async throws {
        let _: Ignored = try await post("/v1/threads/\(Self.segment(threadId))/stop", json: [:])
    }

    /// The model the thread is on, with the ones its engine offers.
    func threadModels(threadId: String) async throws -> ThreadModels {
        try await get("/v1/threads/\(Self.segment(threadId))/models")
    }

    func teardownPreview(threadId: String) async throws -> TeardownPreview {
        try await get("/v1/threads/\(Self.segment(threadId))/teardown", timeout: 30)
    }

    /// Deletes the thread, its workspace and its worktree on the Mac.
    func teardown(threadId: String, deleteBranch: Bool) async throws {
        let _: Ignored = try await post(
            "/v1/threads/\(Self.segment(threadId))/teardown",
            json: ["deleteBranch": deleteBranch],
            timeout: 120
        )
    }

    /// Ticks or unticks Delete once merged for the thread.
    func setDeleteWhenMerged(threadId: String, on: Bool) async throws {
        let _: Ignored = try await post(
            "/v1/threads/\(Self.segment(threadId))/delete-when-merged",
            json: ["on": on]
        )
    }

    func resolveApproval(id: String, approved: Bool, denyReason: String?) async throws {
        let _: Ignored = try await post(
            "/v1/approvals/\(Self.segment(id))",
            json: ["approved": approved, "denyReason": denyReason ?? NSNull()] as [String: Any]
        )
    }

    func answerQuestion(id: String, answers: [String: String]) async throws {
        let _: Ignored = try await post("/v1/questions/\(Self.segment(id))", json: ["answers": answers])
    }

    /// Nil when the reference isn't a showable image or recording.
    func resolveMedia(source: String, workdir: String?) async throws -> RemoteMedia? {
        let media: RemoteMedia? = try await post(
            "/v1/media/resolve",
            json: ["source": source, "workdir": workdir ?? NSNull()] as [String: Any]
        )
        return media
    }

    /// Bytes of a file in the Mac's media folder; `path` is what `resolveMedia` gave.
    func mediaData(path: String) async throws -> Data {
        guard path.hasPrefix("/v1/media/") else { throw RunnerError.unreadable("media path") }
        return try await data(for: request("GET", path, timeout: 60))
    }

    /// For a player that can't set a header: the token rides in the query, which the runner
    /// allows for exactly this.
    func mediaURLWithToken(path: String) -> URL? {
        guard path.hasPrefix("/v1/media/"), let token else { return nil }
        return endpoint.url(path, query: [URLQueryItem(name: "token", value: token)])
    }

    func socketRequest() throws -> URLRequest {
        var request = try authorized("/v1/ws", scheme: "ws")
        request.timeoutInterval = 15
        return request
    }

    /// An id as one path segment, whatever is in it.
    static func segment(_ id: String) -> String {
        var allowed = CharacterSet.urlPathAllowed
        allowed.remove(charactersIn: "/?#")
        return id.addingPercentEncoding(withAllowedCharacters: allowed) ?? id
    }
}
