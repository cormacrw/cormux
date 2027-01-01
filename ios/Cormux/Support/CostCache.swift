import Foundation

/// A cache that keeps at most `countLimit` entries costing at most `costLimit` between them,
/// letting go of the least recently used first. `NSCache` takes a cost limit too, but only as a
/// hint: it was measured holding twenty 24 MB pictures under a 48 MB limit.
///
/// Not thread-safe: keep it on one actor.
final class CostCache<Key: Hashable, Value> {
    private struct Entry {
        var value: Value
        var cost: Int
        var used: UInt64
    }

    let countLimit: Int
    let costLimit: Int
    private var entries: [Key: Entry] = [:]
    private var clock: UInt64 = 0
    private(set) var totalCost = 0

    init(countLimit: Int, costLimit: Int) {
        self.countLimit = countLimit
        self.costLimit = costLimit
    }

    var count: Int { entries.count }

    func value(for key: Key) -> Value? {
        guard var entry = entries[key] else { return nil }
        clock += 1
        entry.used = clock
        entries[key] = entry
        return entry.value
    }

    /// Keeps `value`. One that costs more than the whole limit isn't kept.
    func set(_ value: Value, for key: Key, cost: Int = 0) {
        remove(key)
        guard cost <= costLimit else { return }
        clock += 1
        entries[key] = Entry(value: value, cost: cost, used: clock)
        totalCost += cost
        while entries.count > countLimit || totalCost > costLimit {
            guard let oldest = entries.min(by: { $0.value.used < $1.value.used })?.key else { break }
            remove(oldest)
        }
    }

    func remove(_ key: Key) {
        if let old = entries.removeValue(forKey: key) { totalCost -= old.cost }
    }

    func removeAll() {
        entries = [:]
        totalCost = 0
    }
}
