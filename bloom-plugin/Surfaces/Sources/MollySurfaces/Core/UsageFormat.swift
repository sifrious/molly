import Foundation

/// Plain-text helpers for Settings → Usage and subscriptions. Foundation only, so the core
/// tests can run them without SwiftUI or a Bloom checkout.
enum UsageFormat {
    static func number(_ value: JSONValue?) -> Double? {
        if case .number(let number)? = value { return number }
        return nil
    }

    /// Formats a used or remaining amount in the record's unit. Nil when Molly could not read it.
    static func amount(_ value: JSONValue?, unit: String?) -> String? {
        guard let number = number(value) else { return nil }
        switch unit {
        case "bytes_memory":
            return String(format: "%.1f GB", number / 1_000_000_000)
        case "output_tokens":
            return tokens(number) + " output tokens"
        default:
            return number.rounded() == number ? String(Int64(number)) : String(number)
        }
    }

    static func tokens(_ number: Double) -> String {
        switch number {
        case 1_000_000...: return String(format: "%.1fM", number / 1_000_000)
        case 1_000...: return String(format: "%.1fk", number / 1_000)
        default: return String(Int64(number))
        }
    }

    static func cost(_ costClass: String?) -> String {
        switch costClass {
        case "local": return "Free (runs on this Mac)"
        case "subscription": return "Included in a subscription"
        case "metered": return "Metered (every request costs money)"
        default: return "Unknown"
        }
    }

    /// "Use #1: reason" for an eligible provider, "Not used: reason" otherwise.
    static func route(_ routing: JSONValue?) -> String {
        let reason = routing?["reason"]?.string ?? ""
        if routing?["eligible"]?.bool == true, let rank = routing?["rank"]?.int {
            return "Use #\(rank): \(reason)"
        }
        return "Not used: \(reason)"
    }

    /// "live", "recent", or "stale", with the observation time when there is one.
    static func freshness(_ record: JSONValue) -> String {
        let label = record["freshness"]?.string ?? "unknown"
        guard let observed = record["observed_at"]?.string else { return label }
        return "\(label) (read \(observed))"
    }

    /// Eligible providers first in routing order, then the rest by cost class: local,
    /// subscription, metered.
    static func ordered(_ providers: [JSONValue]) -> [JSONValue] {
        func key(_ record: JSONValue) -> (Int, Int, String) {
            let costs = ["local": 0, "subscription": 1, "metered": 2]
            let eligible = record["routing"]?["eligible"]?.bool == true
            let rank = eligible ? (record["routing"]?["rank"]?.int ?? 9) : 10
            return (rank, costs[record["cost_class"]?.string ?? ""] ?? 3, record["provider"]?.string ?? "")
        }
        return providers.sorted { key($0) < key($1) }
    }
}
