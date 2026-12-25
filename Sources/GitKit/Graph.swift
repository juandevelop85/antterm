import AntBridge

public struct GraphSegment: Equatable {
    public var from: Int, to: Int, color: Int
    /// true: del borde superior al centro de la fila; false: del centro al borde inferior.
    public var top: Bool
}
public struct GraphRow: Equatable {
    public var column: Int, color: Int
    public var width: Int
    public var segments: [GraphSegment]
}

public enum Graph {
    /// Asigna carriles a una lista donde cada commit aparece antes que sus padres.
    public static func layout(_ commits: [Commit]) -> [GraphRow] {
        var r = git("layout") { $0.commits(commits) }
        return r.list { GraphRow(column: $0.int(), color: $0.int(), width: $0.int(), segments: $0.list {
            GraphSegment(from: $0.int(), to: $0.int(), color: $0.int(), top: $0.bool())
        }) }
    }
}
