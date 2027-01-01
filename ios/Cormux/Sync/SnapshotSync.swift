import Foundation

/// Decides when the snapshot has to be read again, from what the live connection says. Pure, so
/// the version and gap rules can be tested without a network.
///
/// The contract: `hello` names the version as the connection opened; every `stateChanged` and
/// `resync` means refetch; versions are consecutive, so a gap means changes were missed.
struct SnapshotSync: Equatable {
    /// The version of the snapshot held now.
    private(set) var held: Int?
    /// The newest version the connection has named.
    private(set) var seen: Int?
    private(set) var fetching = false
    /// Something asked for a fresh read while one was under way and a version can't settle it.
    private(set) var owed = false
    /// Gaps noticed in `stateChanged` versions, for the status screen and tests.
    private(set) var gaps = 0

    enum Action: Equatable {
        case none
        case fetch
    }

    /// A new connection: versions from the last one say nothing about this one.
    mutating func connectionOpened() {
        seen = nil
    }

    mutating func hello(version: Int) -> Action {
        seen = version
        // Whatever changed while there was no connection is in the gap between the two.
        return held == version ? .none : want(force: false)
    }

    mutating func stateChanged(version: Int) -> Action {
        var missed = false
        if let seen, version != seen + 1 {
            gaps += 1
            missed = true
        }
        seen = max(seen ?? version, version)
        // A gap means a change this client was never told of: the read under way may have
        // started before it, so another is owed whatever version that read comes back with.
        return want(force: missed)
    }

    mutating func resync() -> Action {
        want(force: true)
    }

    /// The app asked on its own account: first load, pull to refresh, back to the foreground.
    mutating func refresh() -> Action {
        want(force: true)
    }

    /// A read came back holding `version`.
    mutating func fetched(version: Int) -> Action {
        fetching = false
        held = version
        if owed || (seen ?? version) > version {
            owed = false
            fetching = true
            return .fetch
        }
        return .none
    }

    /// A read failed. Whoever retries asks again; nothing is owed until then.
    mutating func fetchFailed() {
        fetching = false
        owed = false
    }

    private mutating func want(force: Bool) -> Action {
        if fetching {
            if force { owed = true }
            return .none
        }
        fetching = true
        return .fetch
    }
}

/// How long to wait before the next try at connecting: doubling from half a second to a cap,
/// with jitter so a Mac waking up isn't asked by everything at the same instant.
struct Backoff: Equatable {
    static let steps: [TimeInterval] = [0.5, 1, 2, 4, 8, 15]

    private(set) var attempt = 0

    /// `jitter` is a number in 0..<1; the delay lands between 75% and 125% of the step.
    mutating func next(jitter: Double = Double.random(in: 0..<1)) -> TimeInterval {
        let base = Self.steps[min(attempt, Self.steps.count - 1)]
        attempt += 1
        return base * (0.75 + 0.5 * jitter)
    }

    mutating func reset() {
        attempt = 0
    }
}

/// What the app shows of the connection. The three the user has to tell apart are
/// `connected`, `unreachable` (the health check fails) and `notPaired` (a 401).
enum LinkState: Equatable {
    /// No Mac has been paired with.
    case unpaired
    /// Trying; nothing has failed yet, or the Mac answers its health check but the stream is down.
    case connecting
    case connected
    /// The health check fails: the Mac is asleep or off the tailnet, or Cormux is closed.
    case unreachable
    /// The Mac answers, and refuses this phone's token.
    case notPaired
}

/// Why a connection attempt failed, from what the runner said next.
enum LinkDiagnosis {
    /// Works out which of the three states a failure means: the open health route says whether
    /// the Mac is there at all, and an authorised route says whether this phone is still welcome.
    static func after(
        failure: Error,
        health: () async throws -> Health,
        authorised: () async throws -> Void
    ) async -> LinkState {
        if case RunnerError.unauthorized = failure { return .notPaired }
        do {
            _ = try await health()
        } catch {
            return .unreachable
        }
        do {
            try await authorised()
        } catch RunnerError.unauthorized {
            return .notPaired
        } catch RunnerError.unreachable {
            return .unreachable
        } catch {
            return .connecting
        }
        return .connecting
    }
}
