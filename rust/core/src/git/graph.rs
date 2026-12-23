use super::repo::Commit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphSegment {
    pub from: usize,
    pub to: usize,
    pub color: usize,
    /// true: del borde superior al centro de la fila; false: del centro al borde inferior.
    pub top: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphRow {
    pub column: usize,
    pub color: usize,
    pub segments: Vec<GraphSegment>,
    pub width: usize,
}

/// Asigna carriles a una lista donde cada commit aparece antes que sus padres.
pub fn layout(commits: &[Commit]) -> Vec<GraphRow> {
    type Lanes<'a> = Vec<Option<(&'a str, usize)>>;
    fn free(lanes: &mut Lanes) -> usize {
        lanes.iter().position(|l| l.is_none()).unwrap_or_else(|| {
            lanes.push(None);
            lanes.len() - 1
        })
    }
    fn at(lanes: &Lanes, id: &str) -> Option<(usize, usize)> {
        lanes.iter().enumerate().find_map(|(i, l)| l.filter(|l| l.0 == id).map(|l| (i, l.1)))
    }
    let mut lanes: Lanes = Vec::new();
    let mut next = 0;
    let mut rows = Vec::with_capacity(commits.len());
    for c in commits {
        let (column, color) = at(&lanes, &c.id).unwrap_or_else(|| {
            next += 1;
            (free(&mut lanes), next - 1)
        });
        let mut segments = Vec::new();
        for (j, l) in lanes.iter().enumerate() {
            if let Some((hash, color)) = *l {
                segments.push(GraphSegment { from: j, to: if hash == c.id { column } else { j }, color, top: true })
            }
        }
        let mut width = lanes.len().max(column + 1);
        for (j, l) in lanes.iter_mut().enumerate() {
            match *l {
                Some((hash, _)) if hash == c.id => *l = None,
                // Carriles que solo pasan de largo.
                Some((_, color)) => segments.push(GraphSegment { from: j, to: j, color, top: false }),
                None => {}
            }
        }
        for (k, parent) in c.parents.iter().enumerate() {
            let (to, lane) = at(&lanes, parent).unwrap_or_else(|| {
                let j = if k == 0 { column } else { free(&mut lanes) };
                let col = if k == 0 { color } else { next };
                next += (k > 0) as usize;
                lanes[j] = Some((parent, col));
                (j, col)
            });
            segments.push(GraphSegment { from: column, to, color: if k == 0 { color } else { lane }, top: false })
        }
        width = width.max(lanes.len());
        while lanes.last().is_some_and(|l| l.is_none()) {
            lanes.pop();
        }
        rows.push(GraphRow { column, color, segments, width })
    }
    rows
}
