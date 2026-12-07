import SwiftUI

/// Settings → Usage and subscriptions: `molly:usage --json` lists each coding agent and model
/// provider with its plan, quota, reset time, recent usage, cost class, availability and
/// freshness, and the provider Molly would give the next task. This screen is read-only: it
/// never changes a setting or sends a provider request. Metered spend is allowed only when
/// the `usage.allow_metered` global setting is true. Change that setting with
/// `molly:settings-set`, or in the Usage group on the Settings form.
struct MollyUsageView: View {
    var body: some View {
        CommandView(["molly:usage", "--json"]) { json, _ in
            UsageForm(json: json)
        }
        .navigationTitle("Usage and Subscriptions")
    }
}

struct UsageForm: View {
    var json: JSONValue

    private var providers: [JSONValue] {
        UsageFormat.ordered(json["providers"]?.array ?? [])
    }

    var body: some View {
        Form {
            Section("Routing suggestion") {
                FieldRow("Next task goes to", json.at("recommendation.next"))
                FieldRow("Why", json.at("recommendation.reason"))
                FieldRow("Order", text: (json.at("recommendation.order")?.array ?? []).compactMap(\.string).joined(separator: " → "))
                FieldRow("Metered spend", text: json.at("policy.allow_metered")?.bool == true ? "Allowed" : "Off")
                FieldRow("Measured", json["observed_at"])
                Text("Molly prefers free local models, then subscriptions you already pay for. Metered API keys are never suggested unless usage.allow_metered is true in global settings.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            ForEach(Array(providers.enumerated()), id: \.offset) { _, record in
                Section(record["label"]?.string ?? record["provider"]?.string ?? "Provider") {
                    LabeledContent("Availability") {
                        StatusBadge(status: record["availability"]?.string)
                    }
                    FieldRow("Cost", text: UsageFormat.cost(record["cost_class"]?.string))
                    FieldRow("Plan", record["plan"])
                    FieldRow("Used", text: UsageFormat.amount(record["used"], unit: record["unit"]?.string))
                    FieldRow("Remaining", text: UsageFormat.amount(record["remaining"], unit: record["unit"]?.string))
                    FieldRow("Resets", record["resets_at"])
                    if let recent = record.at("recent.last_7d"), let requests = recent["requests"]?.int {
                        FieldRow("Last 7 days", text: "\(requests) requests, \(UsageFormat.tokens(UsageFormat.number(recent["output_tokens"]) ?? 0)) output tokens")
                    }
                    FieldRow("Freshness", text: UsageFormat.freshness(record))
                    FieldRow("Routing", text: UsageFormat.route(record["routing"]))
                    FieldRow("Source", record["source"])
                    ForEach(Array((record["notes"]?.array ?? []).compactMap(\.string).enumerated()), id: \.offset) { _, note in
                        Text(note)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
            }
            Section {
                RawJSONDisclosure(json: json)
            }
        }
        .formStyle(.grouped)
    }
}
