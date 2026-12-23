import CoreGraphics
import Foundation

public enum SplitAxis { case horizontal, vertical } // horizontal = paneles lado a lado
public enum Direction: String { case left, right, up, down }

/// Árbol de divisiones independiente de la interfaz. Coordenadas con origen arriba a la izquierda.
public indirect enum SplitTree<ID: Hashable> {
    case leaf(ID)
    case split(key: UUID, axis: SplitAxis, ratio: CGFloat, a: SplitTree, b: SplitTree)

    public static var gap: CGFloat { 1 }

    public var leaves: [ID] {
        switch self {
        case .leaf(let id): return [id]
        case .split(_, _, _, let a, let b): return a.leaves + b.leaves
        }
    }
    public func splitting(_ target: ID, with new: ID, toward d: Direction) -> SplitTree {
        switch self {
        case .leaf(let id):
            guard id == target else { return self }
            let axis: SplitAxis = d == .left || d == .right ? .horizontal : .vertical
            let first = d == .left || d == .up
            return .split(key: UUID(), axis: axis, ratio: 0.5, a: .leaf(first ? new : id), b: .leaf(first ? id : new))
        case .split(let k, let ax, let r, let a, let b):
            return .split(key: k, axis: ax, ratio: r, a: a.splitting(target, with: new, toward: d), b: b.splitting(target, with: new, toward: d))
        }
    }
    public func removing(_ target: ID) -> SplitTree? {
        switch self {
        case .leaf(let id): return id == target ? nil : self
        case .split(let k, let ax, let r, let a, let b):
            guard let na = a.removing(target) else { return b }
            guard let nb = b.removing(target) else { return a }
            return .split(key: k, axis: ax, ratio: r, a: na, b: nb)
        }
    }

    public struct Divider { public let key: UUID, axis: SplitAxis, rect: CGRect, parent: CGRect }

    public func layout(in r: CGRect) -> (panes: [ID: CGRect], dividers: [Divider]) {
        switch self {
        case .leaf(let id): return ([id: r], [])
        case .split(let key, let axis, let ratio, let a, let b):
            let ra, rb, rd: CGRect
            if axis == .horizontal {
                let w = ((r.width - Self.gap) * ratio).rounded()
                ra = CGRect(x: r.minX, y: r.minY, width: w, height: r.height)
                rd = CGRect(x: r.minX + w, y: r.minY, width: Self.gap, height: r.height)
                rb = CGRect(x: rd.maxX, y: r.minY, width: max(0, r.width - w - Self.gap), height: r.height)
            } else {
                let h = ((r.height - Self.gap) * ratio).rounded()
                ra = CGRect(x: r.minX, y: r.minY, width: r.width, height: h)
                rd = CGRect(x: r.minX, y: r.minY + h, width: r.width, height: Self.gap)
                rb = CGRect(x: r.minX, y: rd.maxY, width: r.width, height: max(0, r.height - h - Self.gap))
            }
            let la = a.layout(in: ra), lb = b.layout(in: rb)
            return (la.panes.merging(lb.panes) { x, _ in x }, [Divider(key: key, axis: axis, rect: rd, parent: r)] + la.dividers + lb.dividers)
        }
    }
    public func settingRatio(_ key: UUID, _ value: CGFloat) -> SplitTree {
        guard case .split(let k, let ax, let r, let a, let b) = self else { return self }
        return .split(key: k, axis: ax, ratio: k == key ? min(max(value, 0.05), 0.95) : r,
                      a: a.settingRatio(key, value), b: b.settingRatio(key, value))
    }
    private func span(_ axis: SplitAxis) -> CGFloat {
        guard case .split(_, let ax, _, let a, let b) = self, ax == axis else { return 1 }
        return a.span(axis) + b.span(axis)
    }
    /// Mismo tamaño para paneles encadenados en el mismo eje.
    public func equalized() -> SplitTree {
        guard case .split(let k, let ax, _, let a, let b) = self else { return self }
        let sa = a.span(ax), sb = b.span(ax)
        return .split(key: k, axis: ax, ratio: sa / (sa + sb), a: a.equalized(), b: b.equalized())
    }
    public func neighbor(of id: ID, _ d: Direction, in r: CGRect) -> ID? {
        let panes = layout(in: r).panes
        guard let me = panes[id] else { return nil }
        let candidates = panes.filter { other, f in
            guard other != id else { return false }
            switch d {
            case .left: return f.maxX <= me.minX && f.minY < me.maxY && f.maxY > me.minY
            case .right: return f.minX >= me.maxX && f.minY < me.maxY && f.maxY > me.minY
            case .up: return f.maxY <= me.minY && f.minX < me.maxX && f.maxX > me.minX
            case .down: return f.minY >= me.maxY && f.minX < me.maxX && f.maxX > me.minX
            }
        }
        // El más cercano; a igualdad, el de más arriba/izquierda.
        return candidates.min { a, b in
            func dist(_ f: CGRect) -> CGFloat {
                switch d { case .left: return me.minX - f.maxX; case .right: return f.minX - me.maxX
                case .up: return me.minY - f.maxY; case .down: return f.minY - me.maxY }
            }
            return (dist(a.value), a.value.minY, a.value.minX) < (dist(b.value), b.value.minY, b.value.minX)
        }?.key
    }
    /// Mueve el divisor más cercano que limita al panel en ese eje.
    public func resizing(_ id: ID, _ d: Direction, by px: CGFloat, in r: CGRect) -> SplitTree {
        let axis: SplitAxis = d == .left || d == .right ? .horizontal : .vertical
        var best: (UUID, CGFloat, CGFloat)?
        func walk(_ t: SplitTree, _ rect: CGRect) {
            guard case .split(let k, let ax, let ratio, let a, let b) = t, t.leaves.contains(id) else { return }
            let size = ax == .horizontal ? rect.width : rect.height
            if ax == axis { best = (k, ratio, size) }
            let l = t.layout(in: rect)
            guard let div = l.dividers.first else { return }
            let inA = a.leaves.contains(id)
            let sub: CGRect
            if ax == .horizontal {
                sub = inA ? CGRect(x: rect.minX, y: rect.minY, width: div.rect.minX - rect.minX, height: rect.height)
                          : CGRect(x: div.rect.maxX, y: rect.minY, width: rect.maxX - div.rect.maxX, height: rect.height)
            } else {
                sub = inA ? CGRect(x: rect.minX, y: rect.minY, width: rect.width, height: div.rect.minY - rect.minY)
                          : CGRect(x: rect.minX, y: div.rect.maxY, width: rect.width, height: rect.maxY - div.rect.maxY)
            }
            walk(inA ? a : b, sub)
        }
        walk(self, r)
        guard let (k, ratio, size) = best, size > 0 else { return self }
        return settingRatio(k, ratio + (d == .left || d == .up ? -px : px) / size)
    }
}
