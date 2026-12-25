import SwiftUI

struct MollyLoopStudioScreen: View {
    @State private var model = MollyModel.shared
    @State private var steps: [CustomLoopStep] = []
    @State private var editingStepID: String? = nil
    @State private var name = ""
    @State private var scopeKind: StepScopeKind = .install
    @State private var scopeValue = ""
    @State private var hook: StepHook = .beforeImplement
    @State private var instructions = ""
    @State private var modelOverride = ""
    @State private var statusMessage = ""
    @State private var previewRepo = ""
    @State private var previewTask = ""
    @State private var previewFiles = ""

    var body: some View {
        NavigationStack {
            List {
                Section(editingStepID == nil ? "Add custom step (saved to loop-steps.json)" : "Edit custom step") {
                    TextField("Step name", text: $name)
                    Picker("Scope", selection: $scopeKind) {
                        ForEach(StepScopeKind.allCases, id: \.self) { kind in
                            Text(kind.label).tag(kind)
                        }
                    }
                    if scopeKind != .install {
                        TextField(scopeKind == .project ? "Project name or repo path" : "Path glob or task prefix", text: $scopeValue)
                    }
                    Picker("Hook stage", selection: $hook) {
                        ForEach(StepHook.allCases, id: \.self) { h in
                            Text(h.label).tag(h)
                        }
                    }
                    TextField("Model override (optional)", text: $modelOverride)
                    TextField("Instructions injected into agentic loop", text: $instructions, axis: .vertical)
                        .lineLimit(3...6)
                    HStack {
                        Button(editingStepID == nil ? "Add step" : "Save changes") { saveStep() }
                            .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty || instructions.trimmingCharacters(in: .whitespaces).isEmpty)
                        if editingStepID != nil {
                            Button("Cancel edit") { resetForm() }
                        }
                    }
                    if !statusMessage.isEmpty {
                        Text(statusMessage).font(.caption).foregroundStyle(.secondary)
                    }
                }

                Section("Configured steps (\(steps.count))") {
                    if steps.isEmpty {
                        Text("No custom steps configured yet.").foregroundStyle(.secondary)
                    }
                    ForEach(Array(steps.enumerated()), id: \.element.id) { index, step in
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text("#\(step.order) \(step.name)").font(.headline)
                                Spacer()
                                Text(step.scopeLabel).font(.caption).foregroundStyle(.secondary)
                                Text(step.hook.rawValue).font(.caption.monospaced()).foregroundStyle(.secondary)
                            }
                            Text(step.instructions).font(.callout).foregroundStyle(.secondary)
                            HStack(spacing: 8) {
                                Button("Edit") { beginEdit(step) }
                                Button(step.enabled ? "Disable" : "Enable") {
                                    steps[index].enabled.toggle()
                                    persist("Toggled \(step.name)")
                                }
                                Button("Up") {
                                    CustomLoopStepStore.move(&steps, id: step.id, direction: -1)
                                    persist("Moved \(step.name) up")
                                }.disabled(index == 0)
                                Button("Down") {
                                    CustomLoopStepStore.move(&steps, id: step.id, direction: 1)
                                    persist("Moved \(step.name) down")
                                }.disabled(index == steps.count - 1)
                                Spacer()
                                Button("Delete", role: .destructive) {
                                    steps.remove(at: index)
                                    persist("Removed \(step.name)")
                                }
                            }
                            .buttonStyle(.bordered)
                        }
                        .padding(.vertical, 4)
                    }
                }

                Section("Effective resolution preview") {
                    TextField("Preview repo/project", text: $previewRepo)
                    TextField("Preview task ID", text: $previewTask)
                    TextField("Preview files (comma-separated)", text: $previewFiles)
                    let files = previewFiles.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
                    let resolved = CustomLoopStepStore.resolve(steps, repo: previewRepo, taskID: previewTask, files: files, isRepair: nil)
                    if resolved.isEmpty {
                        Text("No enabled steps match this target.").foregroundStyle(.secondary)
                    } else {
                        ForEach(resolved) { step in
                            VStack(alignment: .leading, spacing: 2) {
                                Text("[\(step.scopeKind.rawValue) / \(step.hook.rawValue)] \(step.name)").font(.caption.bold())
                                Text(step.instructions).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
            .navigationTitle("Loop Studio")
            .task(id: model.projectPath) { steps = CustomLoopStepStore.load(from: stepsFile) }
        }
    }

    private var stepsFile: URL { CustomLoopStepStore.defaultURL(project: model.projectPath) }

    private func beginEdit(_ step: CustomLoopStep) {
        editingStepID = step.id
        name = step.name
        scopeKind = step.scopeKind
        scopeValue = step.scopeValue
        hook = step.hook
        modelOverride = step.model ?? ""
        instructions = step.instructions
        statusMessage = "Editing \(step.name)…"
    }

    private func resetForm() {
        editingStepID = nil
        name = ""
        scopeKind = .install
        scopeValue = ""
        hook = .beforeImplement
        modelOverride = ""
        instructions = ""
    }

    private func saveStep() {
        if let id = editingStepID {
            if CustomLoopStepStore.replaceStep(&steps, id: id, name: name, scopeKind: scopeKind, scopeValue: scopeValue, hook: hook, instructions: instructions, model: modelOverride) {
                persist("Updated step \(name)")
                resetForm()
            }
            return
        }
        addStep()
    }

    private func addStep() {
        let nextOrder = (steps.map(\.order).max() ?? 0) + 10
        let trimmedModel = modelOverride.trimmingCharacters(in: .whitespaces)
        let step = CustomLoopStep(
            name: name.trimmingCharacters(in: .whitespaces),
            enabled: true,
            order: nextOrder,
            hook: hook,
            scopeKind: scopeKind,
            scopeValue: scopeKind == .install ? "" : scopeValue.trimmingCharacters(in: .whitespaces),
            instructions: instructions.trimmingCharacters(in: .whitespaces),
            model: trimmedModel.isEmpty ? nil : trimmedModel
        )
        steps.append(step)
        persist("Added \(step.name)")
        name = ""
        instructions = ""
        modelOverride = ""
    }

    private func persist(_ message: String) {
        do {
            try CustomLoopStepStore.save(steps, to: stepsFile)
            statusMessage = "\(message) (saved to \(stepsFile.path))"
        } catch {
            statusMessage = "Failed to save: \(error.localizedDescription)"
        }
    }
}
