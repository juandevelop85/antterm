import AppKit
import GitKit
import SwiftUI

/// Aloja SwiftUI y reserva ⌘↩ para confirmar solo cuando se escribe en el panel.
final class GitPanelHost: NSHostingView<GitPanelView> {
    private let model: GitPanelModel
    init(model: GitPanelModel) { self.model = model; super.init(rootView: GitPanelView(m: model)); sizingOptions = [] }
    required init(rootView: GitPanelView) { model = rootView.m; super.init(rootView: rootView) }
    required init?(coder: NSCoder) { fatalError() }
    override func performKeyEquivalent(with e: NSEvent) -> Bool {
        guard let r = window?.firstResponder as? NSView, r.isDescendant(of: self) else { return false }
        let f = e.modifierFlags.intersection([.command, .shift, .option, .control])
        if f == .command, e.keyCode == 36, model.tab == .changes { model.commit(); return true }
        return super.performKeyEquivalent(with: e)
    }
    override func cancelOperation(_ s: Any?) { model.focusTerminal() }
}

private let laneColors: [Color] = [.blue, .orange, .green, .purple, .pink, .teal, .yellow, .red]
private func laneColor(_ i: Int) -> Color { laneColors[i % laneColors.count] }

/// Sin @State: el estado vive en el modelo (y así compila solo con las Command Line Tools).
struct GitPanelView: View {
    @ObservedObject var m: GitPanelModel

    var body: some View {
        VStack(spacing: 0) {
            if m.repo == nil {
                VStack(spacing: 8) {
                    Image(systemName: "arrow.triangle.branch").font(.largeTitle).foregroundStyle(.tertiary)
                    Text("Sin repositorio Git").font(.headline)
                    Text("Entra con `cd` en una carpeta con Git y aparecerá aquí.").font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
                }.padding(24).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                header.padding(12)
                if m.snap.base != nil { OriginView(m: m).padding(.horizontal, 12).padding(.bottom, 10) }
                if let op = m.snap.operation { banner(op).padding(.horizontal, 12).padding(.bottom, 10) }
                Picker("Sección", selection: $m.tab) {
                    Text("Grafo").tag(GitPanelModel.Tab.graph)
                    Text(m.snap.changes.isEmpty ? "Cambios" : "Cambios (\(m.snap.changes.count))").tag(GitPanelModel.Tab.changes)
                    Text("PR").tag(GitPanelModel.Tab.pr)
                }.pickerStyle(.segmented).labelsHidden().padding(.horizontal, 12).padding(.bottom, 8)
                Divider()
                switch m.tab {
                case .graph: GraphView(m: m)
                case .changes: ChangesView(m: m)
                case .pr: PRView(m: m)
                }
                status
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(Color(nsColor: m.background))
        .font(.system(size: 12))
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Text((m.repo.map { $0.root as NSString })?.lastPathComponent ?? "").font(.system(size: 14, weight: .semibold)).lineLimit(1).truncationMode(.middle)
                Spacer()
                if m.busy != nil { ProgressView().controlSize(.small) }
                Menu {
                    Button("Actualizar panel") { m.refresh(); m.reloadPR() }
                    Divider()
                    Button("Pull con rebase") { m.pull(.rebase) }.disabled(m.snap.upstream == nil)
                    Button("Pull con merge") { m.pull(.merge) }.disabled(m.snap.upstream == nil)
                    Button("Forzar push…") { m.forcePush() }.disabled(!m.snap.isPublished)
                    Divider()
                    Button("Guardar cambios en stash") { m.stash() }.disabled(m.snap.changes.isEmpty || m.snap.head == nil)
                    Button("Recuperar último stash (\(m.snap.stashes))") { m.stashPop() }.disabled(m.snap.stashes == 0)
                    Button("Deshacer último commit…") { m.undoCommit() }.disabled(m.snap.commits.first(where: { $0.id == m.snap.head })?.parents.isEmpty ?? true)
                } label: { Image(systemName: "ellipsis.circle") }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().accessibilityLabel("Más acciones de Git")
            }
            Menu {
                Button("Nueva rama…") { m.newBranch() }
                Section("Locales") { ForEach(m.snap.branches.filter { !$0.isRemote && $0.name != m.snap.branch }.prefix(30)) { b in Button(b.name) { m.switchTo(b) } } }
                Section("Remotas") { ForEach(m.snap.branches.filter(\.isRemote).prefix(30)) { b in Button(b.name) { m.switchTo(b) } } }
            } label: { Label(m.snap.branch ?? "HEAD suelto en \(m.snap.head?.prefix(7) ?? "")", systemImage: "arrow.triangle.branch").lineLimit(1) }
                .help("Cambiar de rama").accessibilityLabel("Rama actual: \(m.snap.branch ?? "ninguna")")
            HStack(spacing: 6) {
                Button { m.fetch() } label: { Text("Fetch") }.disabled(m.snap.remote == nil)
                Button { m.pull() } label: { Text(m.snap.behind > 0 ? "Pull ↓\(m.snap.behind)" : "Pull") }.disabled(m.snap.upstream == nil)
                    .help("Solo avance rápido; hay más opciones en el menú •••")
                Button { m.push() } label: { Text(!m.snap.isPublished ? "Publicar rama" : m.snap.ahead > 0 ? "Push ↑\(m.snap.ahead)" : "Push") }
                    .disabled(m.snap.remote == nil || m.snap.branch == nil || m.snap.head == nil)
            }.controlSize(.small).disabled(m.busy != nil)
        }
    }

    private func banner(_ op: GitKit.Operation) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Label("\(op.rawValue) en curso" + (m.snap.conflicts > 0 ? " · \(m.snap.conflicts) en conflicto" : ""), systemImage: "exclamationmark.triangle.fill").foregroundStyle(.orange)
            HStack {
                Button("Continuar") { m.resolve(.continue) }.disabled(m.snap.conflicts > 0)
                if op != .merge { Button("Omitir") { m.resolve(.skip) } }
                Button("Abortar") { m.resolve(.abort) }
            }.controlSize(.small).disabled(m.busy != nil)
        }.padding(8).frame(maxWidth: .infinity, alignment: .leading).background(.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: 6))
    }

    @ViewBuilder private var status: some View {
        if let b = m.busy { Divider(); Text(b).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading).padding(8) }
        else if let n = m.notice {
            Divider()
            HStack(alignment: .top) {
                Image(systemName: n.isError ? "xmark.octagon.fill" : "checkmark.circle.fill").foregroundStyle(n.isError ? .red : .green)
                ScrollView { Text(n.text).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading) }.frame(maxHeight: n.isError ? 110 : 18).fixedSize(horizontal: false, vertical: true)
                Button { m.notice = nil } label: { Image(systemName: "xmark") }.buttonStyle(.plain).accessibilityLabel("Cerrar aviso")
            }.padding(8)
        }
    }
}

/// De dónde sale la rama: la base, el punto de bifurcación y los commits de cada lado.
private struct OriginView: View {
    @ObservedObject var m: GitPanelModel
    var body: some View {
        if let b = m.snap.base {
            VStack(alignment: .leading, spacing: 6) {
                Canvas { c, s in
                    let y1 = s.height - 9, y0: CGFloat = 9, fork = s.width * 0.3
                    var base = Path(); base.move(to: CGPoint(x: 0, y: y1)); base.addLine(to: CGPoint(x: s.width, y: y1))
                    c.stroke(base, with: .color(.orange), lineWidth: 2)
                    var br = Path(); br.move(to: CGPoint(x: fork, y: y1))
                    br.addCurve(to: CGPoint(x: fork + 34, y: y0), control1: CGPoint(x: fork + 18, y: y1), control2: CGPoint(x: fork + 14, y: y0))
                    br.addLine(to: CGPoint(x: s.width, y: y0)); c.stroke(br, with: .color(.blue), lineWidth: 2)
                    func dots(_ n: Int, _ y: CGFloat, _ from: CGFloat, _ color: Color) {
                        let k = min(n, 6)
                        for i in 0..<k { let x = from + (s.width - 6 - from) * CGFloat(i + 1) / CGFloat(k); c.fill(Path(ellipseIn: CGRect(x: x - 4, y: y - 4, width: 8, height: 8)), with: .color(color)) }
                    }
                    dots(b.ahead, y0, fork + 34, .blue); dots(b.behind, y1, fork + 34, .orange)
                    let f = Path(ellipseIn: CGRect(x: fork - 5, y: y1 - 5, width: 10, height: 10))
                    c.fill(f, with: .color(Color(nsColor: m.background))); c.stroke(f, with: .color(.orange), lineWidth: 2)
                }.frame(height: 38).accessibilityHidden(true)
                HStack(spacing: 4) {
                    Text("Sale de").foregroundStyle(.secondary)
                    Menu(b.name) {
                        Button("Detectar automáticamente") { m.chooseBase(nil) }
                        Divider()
                        ForEach(m.snap.branches.filter { $0.name != m.snap.branch }.prefix(40)) { x in Button(x.name) { m.chooseBase(x.name) } }
                    }.menuStyle(.borderlessButton).fixedSize().foregroundStyle(.orange)
                    Text("en \(b.mergeBase.prefix(7))").foregroundStyle(.secondary).font(.system(size: 11, design: .monospaced))
                    Spacer()
                    if b.behind > 0 {
                        Menu("Poner al día") {
                            Button("Rebase sobre \(b.name)…") { m.rebase() }
                            Button("Fusionar \(b.name) aquí") { m.mergeBase() }
                        }.menuStyle(.borderlessButton).fixedSize().disabled(m.busy != nil || m.snap.operation != nil)
                    }
                }.lineLimit(1)
                Text("\(b.ahead) \(b.ahead == 1 ? "commit propio" : "commits propios") · \(b.behind) por detrás" + (b.source == .defaultBranch ? " · origen supuesto" : ""))
                    .foregroundStyle(.secondary).font(.system(size: 11))
                    .help("Git no guarda de qué rama nació otra. Se deduce del reflog o de la rama principal; puedes elegirla a mano.")
            }.padding(8).background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 6))
        }
    }
}

private struct GraphView: View {
    @ObservedObject var m: GitPanelModel
    private static let rowHeight: CGFloat = 38, step: CGFloat = 12

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Menu {
                    Button("Rama actual y su origen") { m.scope = .branch }
                    Button("Todas las ramas") { m.scope = .all }
                    Menu("Comparar con…") { ForEach(m.snap.branches.filter { $0.name != m.snap.branch }.prefix(40)) { b in Button(b.name) { m.scope = .compare(b.name) } } }
                } label: { Text(scopeName) }.menuStyle(.borderlessButton).fixedSize()
                Spacer()
                if !m.selection.isEmpty { Text("\(m.selection.count) sel.").foregroundStyle(.secondary) }
            }.padding(.horizontal, 12).padding(.vertical, 6)
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(Array(zip(m.snap.commits, m.rows)), id: \.0.id) { c, r in row(c, r) }
                    if m.snap.hasMore { Button("Cargar más") { m.loadMore() }.padding(8) }
                }
                if m.snap.head == nil { Text("Aún no hay commits.").foregroundStyle(.secondary).padding(24) }
            }
            if !m.selected.isEmpty { actions }
        }
    }
    private var scopeName: String {
        switch m.scope { case .branch: return "Rama actual y su origen"; case .all: return "Todas las ramas"; case .compare(let b): return "Comparando con \(b)" }
    }

    private func row(_ c: Commit, _ r: GraphRow) -> some View {
        let lanes = CGFloat(min(max(r.width, 1), 9)) * Self.step + 6
        let own = m.snap.own.contains(c.id), fork = m.snap.base?.mergeBase == c.id, selected = m.selection.contains(c.id)
        return HStack(spacing: 6) {
            Canvas { g, s in
                func x(_ i: Int) -> CGFloat { CGFloat(i) * Self.step + 9 }
                let mid = s.height / 2
                for seg in r.segments {
                    let a = CGPoint(x: x(seg.from), y: seg.top ? 0 : mid), b = CGPoint(x: x(seg.to), y: seg.top ? mid : s.height)
                    var p = Path(); p.move(to: a)
                    if a.x == b.x { p.addLine(to: b) } else { p.addCurve(to: b, control1: CGPoint(x: a.x, y: (a.y + b.y) / 2), control2: CGPoint(x: b.x, y: (a.y + b.y) / 2)) }
                    g.stroke(p, with: .color(laneColor(seg.color)), lineWidth: 2)
                }
                let dot = Path(ellipseIn: CGRect(x: x(r.column) - 5, y: mid - 5, width: 10, height: 10))
                g.fill(dot, with: .color(c.id == m.snap.head ? .white : c.parents.count > 1 ? Color(nsColor: m.background) : laneColor(r.color)))
                g.stroke(dot, with: .color(laneColor(r.color)), lineWidth: 2)
            }.frame(width: lanes, height: Self.rowHeight).clipped()
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 4) {
                    if fork { chip("origen", .orange, "arrow.triangle.branch") }
                    ForEach(c.refs.prefix(2), id: \.self) { ref in chip(ref.name, ref.kind == .head ? .blue : ref.kind == .local ? .green : ref.kind == .tag ? .yellow : .gray, ref.kind == .tag ? "tag" : nil) }
                    if c.refs.count > 2 { Text("+\(c.refs.count - 2)").foregroundStyle(.secondary).font(.system(size: 10)) }
                    Text(c.subject).lineLimit(1).fontWeight(own ? .medium : .regular).foregroundStyle(own || m.snap.base == nil ? .primary : .secondary)
                }
                Text("\(c.short) · \(c.author) · \(Self.age(c.date))").font(.system(size: 10)).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .padding(.leading, 6).padding(.trailing, 8).frame(height: Self.rowHeight)
        .background(selected ? Color.accentColor.opacity(0.25) : .clear).contentShape(Rectangle())
        .onTapGesture(count: 2) { m.showCommit(c) }
        .simultaneousGesture(TapGesture().onEnded { m.toggle(c, extend: NSEvent.modifierFlags.contains(.command)) })
        .contextMenu {
            Button("Ver cambios") { m.showCommit(c) }
            Button("Copiar hash") { m.copy(c.id) }
            Divider()
            Button("Cherry-pick aquí") { m.cherryPick([c]) }
            Button("Revertir…") { m.revert([c]) }
            Button("Nueva rama desde aquí…") { m.newBranch(at: c) }
            Button("Ir a este commit…") { m.detach(c) }
        }
        .accessibilityElement(children: .combine).accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { m.toggle(c, extend: false) }
        .help("Clic: seleccionar · ⌘clic: varios · doble clic: ver cambios")
    }
    private func chip(_ t: String, _ c: Color, _ icon: String? = nil) -> some View {
        HStack(spacing: 2) { if let icon { Image(systemName: icon).font(.system(size: 8)) }; Text(t).lineLimit(1).truncationMode(.middle) }
            .font(.system(size: 10, weight: .medium)).padding(.horizontal, 5).padding(.vertical, 1).background(c.opacity(0.25), in: Capsule()).frame(maxWidth: 120, alignment: .leading).fixedSize(horizontal: true, vertical: false)
    }
    private static func age(_ d: Date) -> String { Date().timeIntervalSince(d) < 60 ? "ahora" : relative.localizedString(for: d, relativeTo: Date()) }
    private static let relative: RelativeDateTimeFormatter = { let f = RelativeDateTimeFormatter(); f.unitsStyle = .short; f.locale = Locale(identifier: "es"); return f }()

    private var actions: some View {
        let c = m.selected, onBranch = c.allSatisfy { m.snap.own.contains($0.id) || $0.id == m.snap.head }
        return VStack(spacing: 0) {
            Divider()
            HStack {
                Button(c.count == 1 ? "Cherry-pick" : "Cherry-pick (\(c.count))") { m.cherryPick(c) }.disabled(onBranch).help(onBranch ? "Ya está en tu rama" : "Aplicar en la rama actual, del más antiguo al más reciente")
                Button("Revertir…") { m.revert(c) }
                if c.count == 1 { Button("Rama…") { m.newBranch(at: c[0]) }; Button("Ver") { m.showCommit(c[0]) } }
                Spacer()
            }.controlSize(.small).padding(8).disabled(m.busy != nil || m.snap.operation != nil)
        }
    }
}

private struct ChangesView: View {
    @ObservedObject var m: GitPanelModel
    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    section("Preparados", m.snap.staged, staged: true)
                    section("Sin preparar", m.snap.unstaged, staged: false)
                    if m.snap.changes.isEmpty {
                        Label("Nada que confirmar", systemImage: "checkmark.circle").foregroundStyle(.secondary).frame(maxWidth: .infinity).padding(24)
                    }
                }
            }
            Divider()
            VStack(alignment: .leading, spacing: 8) {
                ZStack(alignment: .topLeading) {
                    TextEditor(text: $m.message).font(.system(size: 12, design: .monospaced)).scrollContentBackground(.hidden).padding(4).accessibilityLabel("Mensaje del commit")
                    if m.message.isEmpty { Text("Mensaje del commit").foregroundStyle(.tertiary).padding(.leading, 9).padding(.top, 4).allowsHitTesting(false) }
                }.frame(height: 72).background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 6))
                HStack {
                    Toggle("Enmendar", isOn: $m.amend).disabled(m.snap.head == nil).help("Sustituye el último commit")
                    Spacer()
                    let first = m.message.prefix { $0 != "\n" }.count
                    if first > 50 { Text("\(first)").foregroundStyle(first > 72 ? .orange : .secondary).help("Conviene que el título no pase de 72 caracteres") }
                    Button("Commit y push") { m.commit(push: true) }.disabled(!m.canCommit || m.snap.remote == nil || m.snap.branch == nil || m.amend)
                    Button("Commit") { m.commit() }.buttonStyle(.borderedProminent).disabled(!m.canCommit).help("⌘↩")
                }.controlSize(.small)
            }.padding(10)
        }
    }
    @ViewBuilder private func section(_ title: String, _ files: [FileChange], staged: Bool) -> some View {
        if !files.isEmpty {
            HStack {
                Text("\(title) (\(files.count))").font(.system(size: 11, weight: .semibold)).foregroundStyle(.secondary)
                Spacer()
                Button(staged ? "Quitar todo" : "Preparar todo") { staged ? m.unstage(files) : m.stageAll() }.buttonStyle(.link).font(.system(size: 11)).disabled(m.busy != nil)
            }.padding(.horizontal, 12).padding(.top, 8).padding(.bottom, 4)
            // Un archivo puede estar en ambas secciones: el identificador incluye sección y estado,
            // o SwiftUI reutilizaría la fila con las acciones de la otra.
            ForEach(files.prefix(500).map { (key: "\(staged)|\($0.index)\($0.worktree)|\($0.path)", file: $0) }, id: \.key) { row($0.file, staged) }
            if files.count > 500 { Text("… y \(files.count - 500) más").foregroundStyle(.secondary).padding(.horizontal, 12) }
        }
    }
    private func row(_ f: FileChange, _ staged: Bool) -> some View {
        let letter = f.isConflict ? "!" : f.isUntracked ? "N" : String(staged ? f.index : f.worktree)
        let color: Color = f.isConflict ? .orange : letter == "D" ? .red : letter == "N" || letter == "A" ? .green : letter == "R" ? .purple : .yellow
        let name = (f.path as NSString).lastPathComponent, dir = (f.path as NSString).deletingLastPathComponent
        return HStack(spacing: 6) {
            Button { staged ? m.unstage([f]) : m.stage([f]) } label: { Image(systemName: staged ? "checkmark.square.fill" : "square") }
                .buttonStyle(.plain).disabled(m.busy != nil).accessibilityLabel("\(staged ? "Quitar" : f.isConflict ? "Marcar como resuelto" : "Preparar") \(f.path)")
            Text(letter).font(.system(size: 11, weight: .bold, design: .monospaced)).foregroundStyle(color).frame(width: 12)
            Text(name.isEmpty ? f.path : name).lineLimit(1).truncationMode(.middle)
            Text(dir).foregroundStyle(.secondary).font(.system(size: 11)).lineLimit(1).truncationMode(.head)
            Spacer(minLength: 0)
            if !staged && !f.isConflict {
                Button { m.discard(f) } label: { Image(systemName: "arrow.uturn.backward") }.buttonStyle(.plain).foregroundStyle(.secondary).disabled(m.busy != nil).help("Descartar…").accessibilityLabel("Descartar \(f.path)")
            }
        }.padding(.horizontal, 12).frame(height: 24).contentShape(Rectangle())
            .onTapGesture { m.showDiff(f, staged: staged) }.help(f.path)
    }
}

private struct PRView: View {
    @ObservedObject var m: GitPanelModel
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                if m.host == nil { info("El remoto no es un servicio web reconocido, así que no hay PR que mostrar.") }
                else if m.snap.branch == nil || m.snap.base == nil { info("Cambia a una rama de trabajo para ver o crear su PR.") }
                else if !m.usesGH { info("Para gestionar la PR aquí hace falta GitHub y la herramienta `gh`."); web }
                else {
                    switch m.pr {
                    case .unknown, .loading: HStack { ProgressView().controlSize(.small); Text("Consultando GitHub…").foregroundStyle(.secondary) }
                    case .failed(let e): Label("No se pudo consultar GitHub", systemImage: "exclamationmark.triangle").foregroundStyle(.orange); Text(e).foregroundStyle(.secondary).textSelection(.enabled); HStack { Button("Reintentar") { m.reloadPR() }; web }
                    case .found(let p): card(p); if p.state != "OPEN" { Divider(); form }
                    case .none: form
                    }
                }
            }.padding(12).frame(maxWidth: .infinity, alignment: .leading)
        }
    }
    private func info(_ t: LocalizedStringKey) -> some View { Text(t).foregroundStyle(.secondary) }
    @ViewBuilder private var web: some View { if m.webPR != nil { Button("Crear en el navegador") { m.openWeb(m.webPR) } } }

    private func card(_ p: PullRequest) -> some View {
        let state = p.isDraft && p.state == "OPEN" ? "Borrador" : ["OPEN": "Abierta", "MERGED": "Fusionada", "CLOSED": "Cerrada"][p.state] ?? p.state
        let review = ["APPROVED": "Aprobada", "CHANGES_REQUESTED": "Cambios solicitados", "REVIEW_REQUIRED": "Pendiente de revisión"][p.review]
        return VStack(alignment: .leading, spacing: 8) {
            Text("\(p.title) ").font(.system(size: 13, weight: .semibold)) + Text("#\(String(p.number))").foregroundStyle(.secondary)
            Text("\(state) · hacia \(p.base)").foregroundStyle(.secondary)
            if let review { Label(review, systemImage: p.review == "APPROVED" ? "checkmark.seal" : "person.crop.circle.badge.clock") }
            if p.passed + p.failed + p.pending > 0 {
                HStack(spacing: 10) {
                    if p.failed > 0 { Label("\(p.failed) con fallo", systemImage: "xmark.circle.fill").foregroundStyle(.red) }
                    if p.pending > 0 { Label("\(p.pending) en curso", systemImage: "clock.fill").foregroundStyle(.yellow) }
                    if p.passed > 0 { Label("\(p.passed) bien", systemImage: "checkmark.circle.fill").foregroundStyle(.green) }
                }
            }
            HStack { Button("Abrir en GitHub") { m.openWeb(URL(string: p.url)) }; Button("Actualizar") { m.reloadPR() } }.controlSize(.small)
        }
    }
    private var form: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Nueva PR: \(m.snap.branch ?? "") → \(m.prBase)").font(.system(size: 12, weight: .semibold))
            if m.snap.base?.ahead == 0 { info("La rama no tiene commits propios todavía.") }
            TextField("Título", text: $m.prTitle).textFieldStyle(.roundedBorder)
            TextEditor(text: $m.prBody).font(.system(size: 12)).scrollContentBackground(.hidden).padding(4).frame(height: 130)
                .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: 6)).accessibilityLabel("Descripción de la PR")
            Toggle("Borrador", isOn: $m.prDraft)
            HStack {
                Button("Crear PR…") { m.createPR() }.buttonStyle(.borderedProminent).disabled(m.busy != nil || m.prTitle.isEmpty || m.snap.base?.ahead == 0)
                web
            }.controlSize(.small)
        }.onAppear { m.fillPR() }
    }
}
