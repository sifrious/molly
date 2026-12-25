import Foundation

public enum StepScopeKind: String, Equatable, CaseIterable, Sendable {
    case install
    case project
    case subset

    public var label: String {
        switch self {
        case .install: return "Install"
        case .project: return "Project"
        case .subset: return "Subset"
        }
    }
}

public enum StepHook: String, Equatable, CaseIterable, Sendable {
    case beforeImplement = "before_implement"
    case duringImplement = "during_implement"
    case afterVerify = "after_verify"
    case beforeRepair = "before_repair"
    case customStage = "custom_stage"

    public var label: String {
        switch self {
        case .beforeImplement: return "Before Implement"
        case .duringImplement: return "During Implement"
        case .afterVerify: return "After Verify"
        case .beforeRepair: return "Before Repair"
        case .customStage: return "Custom Stage"
        }
    }

    public func applies(isRepair: Bool) -> Bool {
        switch self {
        case .beforeImplement, .duringImplement, .customStage: return true
        case .beforeRepair, .afterVerify: return isRepair
        }
    }
}

/// Canonical custom loop step matching crates/molly-run/src/custom_steps.rs (<state>/loop-steps.json).
public struct CustomLoopStep: Equatable, Identifiable, Sendable {
    public var id: String
    public var name: String
    public var enabled: Bool
    public var order: Int
    public var hook: StepHook
    public var scopeKind: StepScopeKind
    public var scopeValue: String
    public var instructions: String
    public var model: String?
    public var createdAtMs: UInt64
    public var updatedAtMs: UInt64

    public init(
        id: String = "step-\(UUID().uuidString.prefix(8).lowercased())",
        name: String,
        enabled: Bool = true,
        order: Int = 10,
        hook: StepHook = .beforeImplement,
        scopeKind: StepScopeKind = .install,
        scopeValue: String = "",
        instructions: String,
        model: String? = nil,
        createdAtMs: UInt64 = UInt64(Date().timeIntervalSince1970 * 1000),
        updatedAtMs: UInt64 = UInt64(Date().timeIntervalSince1970 * 1000)
    ) {
        self.id = id
        self.name = name
        self.enabled = enabled
        self.order = order
        self.hook = hook
        self.scopeKind = scopeKind
        self.scopeValue = scopeKind == .install ? "" : scopeValue
        self.instructions = instructions
        self.model = model
        self.createdAtMs = createdAtMs
        self.updatedAtMs = updatedAtMs
    }

    public var scopeLabel: String {
        switch scopeKind {
        case .install: return "Install"
        case .project: return scopeValue.isEmpty ? "Project (any)" : "Project (\(scopeValue))"
        case .subset: return scopeValue.isEmpty ? "Subset" : "Subset (\(scopeValue))"
        }
    }

    public var scopeRank: Int {
        switch scopeKind {
        case .install: return 0
        case .project: return 1
        case .subset: return 2
        }
    }

    func toDictionary() -> [String: Any] {
        var dict: [String: Any] = [
            "id": id,
            "name": name,
            "enabled": enabled,
            "order": order,
            "hook": hook.rawValue,
            "scope_kind": scopeKind.rawValue,
            "scope_value": scopeKind == .install ? "" : scopeValue,
            "instructions": instructions,
            "created_at_ms": NSNumber(value: createdAtMs),
            "updated_at_ms": NSNumber(value: updatedAtMs),
        ]
        if let model, !model.isEmpty {
            dict["model"] = model
        }
        return dict
    }

    static func fromDictionary(_ dict: [String: Any]) -> CustomLoopStep? {
        guard let id = dict["id"] as? String,
              let name = dict["name"] as? String else { return nil }
        let enabled = (dict["enabled"] as? Bool) ?? true
        let order = (dict["order"] as? Int) ?? (dict["order"] as? NSNumber)?.intValue ?? 10
        let hookRaw = (dict["hook"] as? String) ?? StepHook.beforeImplement.rawValue
        let hook = StepHook(rawValue: hookRaw) ?? .beforeImplement
        let scopeRaw = (dict["scope_kind"] as? String) ?? StepScopeKind.install.rawValue
        let scopeKind = StepScopeKind(rawValue: scopeRaw) ?? .install
        let scopeValue = (dict["scope_value"] as? String) ?? ""
        let instructions = (dict["instructions"] as? String) ?? ""
        let model = dict["model"] as? String
        let createdAtMs = (dict["created_at_ms"] as? NSNumber)?.uint64Value ?? 0
        let updatedAtMs = (dict["updated_at_ms"] as? NSNumber)?.uint64Value ?? 0
        return CustomLoopStep(
            id: id,
            name: name,
            enabled: enabled,
            order: order,
            hook: hook,
            scopeKind: scopeKind,
            scopeValue: scopeValue,
            instructions: instructions,
            model: model,
            createdAtMs: createdAtMs,
            updatedAtMs: updatedAtMs
        )
    }
}

public enum CustomLoopStepStore {
    public static let filename = "loop-steps.json"

    /// The folder where `molly-core run` keeps the runs of a project and reads its custom steps:
    /// `MOLLY_STATE_DIR`, else `.molly/runs` in the project, which is the default of `--state`.
    public static func stateFolder(
        project: String?,
        environment: [String: String] = ProcessInfo.processInfo.environment
    ) -> URL {
        if let stateDir = environment["MOLLY_STATE_DIR"], !stateDir.isEmpty {
            return URL(fileURLWithPath: stateDir)
        }
        let root = project.map { URL(fileURLWithPath: $0) } ?? FileManager.default.homeDirectoryForCurrentUser
        return root.appendingPathComponent(".molly/runs")
    }

    public static func defaultURL(
        project: String? = nil,
        environment: [String: String] = ProcessInfo.processInfo.environment
    ) -> URL {
        stateFolder(project: project, environment: environment).appendingPathComponent(filename)
    }

    public static func load(from url: URL = defaultURL()) -> [CustomLoopStep] {
        guard let data = try? Data(contentsOf: url),
              let raw = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]] else {
            return []
        }
        return raw.compactMap(CustomLoopStep.fromDictionary)
            .sorted { ($0.order, $0.id) < ($1.order, $1.id) }
    }

    public static func save(_ steps: [CustomLoopStep], to url: URL = defaultURL()) throws {
        let dir = url.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let payload = steps.map { $0.toDictionary() }
        let data = try JSONSerialization.data(withJSONObject: payload, options: [.prettyPrinted, .sortedKeys])
        try data.write(to: url, options: .atomic)
    }

    public static func resolve(
        _ steps: [CustomLoopStep],
        repo: String,
        taskID: String = "",
        files: [String] = [],
        isRepair: Bool? = nil
    ) -> [CustomLoopStep] {
        let matched = steps.filter { step in
            guard step.enabled else { return false }
            if let isRepair, !step.hook.applies(isRepair: isRepair) {
                return false
            }
            let val = step.scopeValue.trimmingCharacters(in: .whitespacesAndNewlines)
            switch step.scopeKind {
            case .install:
                return true
            case .project:
                if val.isEmpty { return true }
                let base = URL(fileURLWithPath: repo).lastPathComponent
                return repo.caseInsensitiveCompare(val) == .orderedSame
                    || base.caseInsensitiveCompare(val) == .orderedSame
                    || repo.lowercased().hasSuffix("/\(val.lowercased())")
            case .subset:
                if val.isEmpty { return true }
                if !taskID.isEmpty && (taskID.caseInsensitiveCompare(val) == .orderedSame || taskID.lowercased().hasPrefix(val.lowercased())) {
                    return true
                }
                let needle = val.trimmingCharacters(in: CharacterSet(charactersIn: "*"))
                return files.contains { file in
                    needle.isEmpty || file.contains(needle)
                }
            }
        }
        return matched.sorted { a, b in
            if a.scopeRank != b.scopeRank { return a.scopeRank < b.scopeRank }
            if a.order != b.order { return a.order < b.order }
            return a.id < b.id
        }
    }

    public static func move(_ steps: inout [CustomLoopStep], id: String, direction: Int) {
        guard let idx = steps.firstIndex(where: { $0.id == id }) else { return }
        let target = idx + direction
        guard target >= 0 && target < steps.count else { return }
        steps.swapAt(idx, target)
        let now = UInt64(Date().timeIntervalSince1970 * 1000)
        for i in steps.indices {
            steps[i].order = (i + 1) * 10
            steps[i].updatedAtMs = now
        }
    }

    @discardableResult
    public static func replaceStep(
        _ steps: inout [CustomLoopStep],
        id: String,
        name: String,
        scopeKind: StepScopeKind,
        scopeValue: String,
        hook: StepHook,
        instructions: String,
        model: String?
    ) -> Bool {
        guard let idx = steps.firstIndex(where: { $0.id == id }) else { return false }
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedInst = instructions.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedName.isEmpty, !trimmedInst.isEmpty else { return false }
        steps[idx].name = trimmedName
        steps[idx].scopeKind = scopeKind
        steps[idx].scopeValue = scopeKind == .install ? "" : scopeValue.trimmingCharacters(in: .whitespacesAndNewlines)
        steps[idx].hook = hook
        steps[idx].instructions = trimmedInst
        let m = model?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        steps[idx].model = m.isEmpty ? nil : m
        steps[idx].updatedAtMs = UInt64(Date().timeIntervalSince1970 * 1000)
        return true
    }
}

public struct RecordedPromptTurn: Equatable, Identifiable, Sendable {
    public let id: String
    public let attempt: Int
    public let stage: String
    public let prompt: String
    public let response: String?
    public let error: String?

    public init(id: String, attempt: Int, stage: String, prompt: String, response: String?, error: String? = nil) {
        self.id = id
        self.attempt = attempt
        self.stage = stage
        self.prompt = prompt
        self.response = response
        self.error = error
    }
}

public enum PromptsSidecarReader {
    public static func load(
        runID: String,
        project: String? = nil,
        environment: [String: String] = ProcessInfo.processInfo.environment
    ) -> [RecordedPromptTurn] {
        guard !runID.isEmpty, !runID.contains("/"), !runID.contains("..") else { return [] }
        let stateDir = CustomLoopStepStore.stateFolder(project: project, environment: environment)
        let path = stateDir.appendingPathComponent(runID).appendingPathComponent("prompts.jsonl")
        guard let raw = try? String(contentsOf: path, encoding: .utf8) else { return [] }
        var byKey: [String: RecordedPromptTurn] = [:]
        var order: [String] = []
        for line in raw.split(separator: "\n") {
            guard let json = JSONValue.parse(String(line)) else { continue }
            let attempt = json["attempt"]?.int ?? 0
            let stage = json["stage"]?.string ?? "step"
            let key = "\(attempt)-\(stage)"
            let prev = byKey[key]
            let prompt = (json["prompt"]?.string).flatMap { $0.isEmpty ? nil : $0 } ?? prev?.prompt ?? ""
            let response = (json["response"]?.string).flatMap { $0.isEmpty ? nil : $0 } ?? prev?.response
            let error = (json["error"]?.string).flatMap { $0.isEmpty ? nil : $0 } ?? prev?.error
            if !prompt.isEmpty || !(response ?? "").isEmpty || !(error ?? "").isEmpty {
                if prev == nil { order.append(key) }
                byKey[key] = RecordedPromptTurn(id: key, attempt: attempt, stage: stage, prompt: prompt, response: response, error: error)
            }
        }
        return order.compactMap { byKey[$0] }
    }
}

public enum WorkspaceSourceReader {
    public static let maxSourceBytes = 262_144

    public static func isSecretOrSensitivePath(_ relPath: String) -> Bool {
        let normalized = relPath.replacingOccurrences(of: "\\", with: "/").lowercased()
        let fileName = normalized.split(separator: "/").last.map(String.init) ?? normalized
        if fileName == ".env" || fileName.hasPrefix(".env.") { return true }
        let blockedNames: Set<String> = [
            "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", "authorized_keys", ".npmrc", ".pypirc",
        ]
        if blockedNames.contains(fileName) { return true }
        for ext in [".pem", ".key", ".p12", ".pfx", ".jks", ".sqlite", ".db"] {
            if fileName.hasSuffix(ext) { return true }
        }
        return fileName.contains("secret") || fileName.contains("credential")
    }

    public static func containsSecretMaterial(_ text: String) -> Bool {
        if text.contains("-----BEGIN ") && text.contains("PRIVATE KEY-----") { return true }
        for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.isEmpty || trimmed.hasPrefix("#") || trimmed.hasPrefix("//") { continue }
            if let eq = trimmed.firstIndex(of: "=") {
                let key = trimmed[..<eq].trimmingCharacters(in: .whitespaces).uppercased()
                let val = trimmed[trimmed.index(after: eq)...].trimmingCharacters(in: CharacterSet(charactersIn: " \t\"'"))
                if !val.isEmpty && !val.hasPrefix("$") && !val.lowercased().contains("example") && !val.lowercased().contains("placeholder") {
                    if key.hasSuffix("_SECRET") || key.hasSuffix("_TOKEN") || key.hasSuffix("_PASSWORD") || key.hasSuffix("_API_KEY") || key == "APP_KEY" || key == "DATABASE_URL" {
                        return true
                    }
                }
            }
        }
        return false
    }

    public static func readExcerpt(workspace: String, filePath: String, maxLines: Int = 45) -> String? {
        let trimmed = filePath.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !trimmed.contains(".."), !isSecretOrSensitivePath(trimmed) else { return nil }
        let rootURL = URL(fileURLWithPath: workspace).standardizedFileURL.resolvingSymlinksInPath()
        let rootPath = rootURL.path.hasSuffix("/") ? rootURL.path : rootURL.path + "/"
        let candidate = trimmed.hasPrefix("/")
            ? URL(fileURLWithPath: trimmed)
            : rootURL.appendingPathComponent(trimmed)
        if let vals = try? candidate.resourceValues(forKeys: [.isSymbolicLinkKey]), vals.isSymbolicLink == true {
            return nil
        }
        let resolved = candidate.standardizedFileURL.resolvingSymlinksInPath()
        guard resolved.path.hasPrefix(rootPath),
              FileManager.default.fileExists(atPath: resolved.path) else {
            return nil
        }
        let rel = String(resolved.path.dropFirst(rootPath.count))
        guard !isSecretOrSensitivePath(rel) else { return nil }
        guard let attrs = try? FileManager.default.attributesOfItem(atPath: resolved.path),
              let fileSize = attrs[.size] as? NSNumber,
              fileSize.intValue <= maxSourceBytes,
              let content = try? String(contentsOf: resolved, encoding: .utf8),
              !containsSecretMaterial(content) else {
            return nil
        }
        let lines = content.split(separator: "\n", omittingEmptySubsequences: false).prefix(maxLines)
        return lines.enumerated().map { idx, line in String(format: "%4d | %@", idx + 1, String(line)) }.joined(separator: "\n")
    }

    /// Source preview for a node returned by the indexed project graph. The node must carry
    /// its stored id, and only file nodes (or nodes that record a file_path) disclose a file.
    static func readIndexedNodeExcerpt(workspace: String, node: JSONValue, maxLines: Int = 45) -> String? {
        guard let id = node["id"]?.string, !id.trimmingCharacters(in: .whitespaces).isEmpty else { return nil }
        let type = node["type"]?.string ?? ""
        let path: String?
        if let filePath = node["metadata"]?["file_path"]?.string, !filePath.isEmpty {
            path = filePath
        } else if ["file", "test", "required_test"].contains(type) {
            path = node["key"]?.string
        } else {
            path = nil
        }
        guard let path else { return nil }
        return readExcerpt(workspace: workspace, filePath: path, maxLines: maxLines)
    }

}

public enum AskModelEndpointPolicy {
    public struct Decision: Equatable, Sendable {
        public let allowed: Bool
        public let sendBearerToken: Bool
        public let reason: String?
    }

    public static func isLoopback(_ raw: String) -> Bool {
        guard let url = URL(string: raw),
              let scheme = url.scheme?.lowercased(),
              scheme == "http" || scheme == "https",
              let host = url.host?.lowercased() else {
            return false
        }
        if host == "localhost" || host == "::1" || host == "[::1]" { return true }
        let parts = host.split(separator: ".", omittingEmptySubsequences: false)
        return parts.count == 4 && parts[0] == "127" && parts.allSatisfy { UInt8($0) != nil }
    }

    public static func sameOrigin(_ a: String, _ b: String) -> Bool {
        guard let ua = URL(string: a), let ub = URL(string: b),
              let sa = ua.scheme?.lowercased(), let sb = ub.scheme?.lowercased(),
              let ha = ua.host?.lowercased(), let hb = ub.host?.lowercased() else {
            return false
        }
        let pa = ua.port ?? (sa == "https" ? 443 : 80)
        let pb = ub.port ?? (sb == "https" ? 443 : 80)
        return sa == sb && ha == hb && pa == pb
    }

    public static func evaluate(endpoint: String, apiKey: String, configuredBaseURL: String? = nil) -> Decision {
        let trimmed = endpoint.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            return Decision(allowed: false, sendBearerToken: false, reason: "No model was called. Enter an OpenAI-compatible endpoint URL. Loopback endpoints (127.0.0.1, localhost, [::1]) need no key; configured remote endpoints also need OPENAI_API_KEY.")
        }
        if isLoopback(trimmed) {
            return Decision(allowed: true, sendBearerToken: false, reason: nil)
        }
        guard let url = URL(string: trimmed), url.scheme?.lowercased() == "https" else {
            return Decision(allowed: false, sendBearerToken: false, reason: "No model was called, because non-loopback endpoint \(trimmed) must use https://.")
        }
        let allowedBase = (configuredBaseURL?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap { $0.isEmpty ? nil : $0 } ?? "https://api.openai.com"
        if !sameOrigin(trimmed, allowedBase) {
            return Decision(allowed: false, sendBearerToken: false, reason: "No model was called, because \(trimmed) is not a configured OpenAI-compatible destination (\(allowedBase)).")
        }
        if apiKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return Decision(allowed: false, sendBearerToken: false, reason: "No model was called, because \(trimmed) is not a loopback endpoint and OPENAI_API_KEY is empty. Set OPENAI_API_KEY, use local Ollama, or point the endpoint at a local server such as http://127.0.0.1:11434/v1/chat/completions.")
        }
        return Decision(allowed: true, sendBearerToken: true, reason: nil)
    }
}

public struct AskModelPromptBuilder {
    public static func buildPrompt(runID: String, step: String, summary: String, question: String) -> String {
        """
        You are inspecting Molly run \(runID) (focus step: \(step)).
        Run summary: \(summary)
        User question: \(question)
        Answer concisely using facts from the run.
        """
    }
}
