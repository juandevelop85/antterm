import Foundation

public struct GraphSegment: Equatable {
    public var from: Int, to: Int, color: Int
    /// true: del borde superior al centro de la fila; false: del centro al borde inferior.
    public var top: Bool
}
public struct GraphRow: Equatable {
    public var column: Int, color: Int
    public var segments: [GraphSegment]
    public var width: Int
}

public enum Graph {
    /// Asigna carriles a una lista donde cada commit aparece antes que sus padres.
    public static func layout(_ commits: [Commit]) -> [GraphRow] {
        struct Lane { var hash: String; var color: Int }
        var lanes: [Lane?] = [], nextColor = 0, rows: [GraphRow] = []
        rows.reserveCapacity(commits.count)
        func free() -> Int {
            if let i = lanes.firstIndex(where: { $0 == nil }) { return i }
            lanes.append(nil); return lanes.count - 1
        }
        for c in commits {
            let column: Int, color: Int
            if let i = lanes.firstIndex(where: { $0?.hash == c.id }) { column = i; color = lanes[i]!.color }
            else { column = free(); color = nextColor; nextColor += 1 }
            var segments: [GraphSegment] = []
            for (j, l) in lanes.enumerated() {
                guard let l else { continue }
                segments.append(GraphSegment(from: j, to: l.hash == c.id ? column : j, color: l.color, top: true))
            }
            var width = max(lanes.count, column + 1)
            for j in lanes.indices where lanes[j]?.hash == c.id { lanes[j] = nil }
            // Carriles que solo pasan de largo.
            for (j, l) in lanes.enumerated() { if let l { segments.append(GraphSegment(from: j, to: j, color: l.color, top: false)) } }
            for (k, parent) in c.parents.enumerated() {
                if let j = lanes.firstIndex(where: { $0?.hash == parent }) {
                    segments.append(GraphSegment(from: column, to: j, color: k == 0 ? color : lanes[j]!.color, top: false))
                } else {
                    let j = k == 0 ? column : free()
                    let col = k == 0 ? color : nextColor
                    if k > 0 { nextColor += 1 }
                    lanes[j] = Lane(hash: parent, color: col)
                    segments.append(GraphSegment(from: column, to: j, color: col, top: false))
                }
            }
            width = max(width, lanes.count)
            while let last = lanes.last, last == nil { lanes.removeLast() }
            rows.append(GraphRow(column: column, color: color, segments: segments, width: width))
        }
        return rows
    }
}
