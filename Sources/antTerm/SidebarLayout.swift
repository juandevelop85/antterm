import AppKit

/// Terminal a la izquierda y panel lateral redimensionable a la derecha.
final class SidebarLayout: NSView {
    let main: NSView, side: NSView
    private var width: CGFloat
    private var dragging = false
    var isSideVisible = false { didSet { side.isHidden = !isSideVisible; needsLayout = true; layoutSubtreeIfNeeded(); needsDisplay = true } }
    var dividerColor = NSColor.separatorColor { didSet { needsDisplay = true } }

    init(main: NSView, side: NSView, width: CGFloat) {
        self.main = main; self.side = side; self.width = width
        super.init(frame: .zero)
        addSubview(main); addSubview(side); side.isHidden = true
    }
    required init?(coder: NSCoder) { fatalError() }
    override var isFlipped: Bool { true }

    private var sideWidth: CGFloat { isSideVisible ? min(max(width, 280), max(280, bounds.width - 240)) : 0 }
    override func layout() {
        super.layout()
        let w = sideWidth, gap: CGFloat = isSideVisible ? 1 : 0
        main.frame = NSRect(x: 0, y: 0, width: max(0, bounds.width - w - gap), height: bounds.height)
        side.frame = NSRect(x: bounds.width - w, y: 0, width: w, height: bounds.height)
        window?.invalidateCursorRects(for: self)
    }
    private var handle: NSRect { NSRect(x: bounds.width - sideWidth - 4, y: 0, width: 6, height: bounds.height) }
    override func draw(_ r: NSRect) {
        guard isSideVisible else { return }
        dividerColor.setFill(); NSRect(x: main.frame.maxX, y: 0, width: 1, height: bounds.height).fill()
    }
    override func hitTest(_ p: NSPoint) -> NSView? {
        let q = superview.map { convert(p, from: $0) } ?? p
        return isSideVisible && handle.contains(q) ? self : super.hitTest(p)
    }
    override func mouseDown(with e: NSEvent) { dragging = true }
    override func mouseDragged(with e: NSEvent) {
        guard dragging else { return }
        width = bounds.width - convert(e.locationInWindow, from: nil).x
        needsLayout = true; needsDisplay = true
    }
    override func mouseUp(with e: NSEvent) { dragging = false }
    override func resetCursorRects() { if isSideVisible { addCursorRect(handle, cursor: .resizeLeftRight) } }
}
