//! Geometry-only Wavefront OBJ subset. No names, paths, comments, textures,
//! materials, custom properties or directives ever pass to Blender.
pub const VERTICES: usize = 60_000;
pub const FACES: usize = 100_000;

pub struct Mesh {
    pub vertices: Vec<[f64; 3]>,
    pub faces: Vec<Vec<usize>>,
    pub extent: [f64; 3],
}

fn index(token: &str, count: usize) -> Option<usize> {
    let mut parts = token.split('/');
    let index = parts.next()?.parse::<isize>().ok()?;
    if let Some(texture) = parts.next() {
        if !texture.is_empty() {
            texture.parse::<isize>().ok()?;
        }
    }
    if let Some(normal) = parts.next() {
        normal.parse::<isize>().ok()?;
    }
    if index == 0 || parts.next().is_some() {
        return None;
    }
    let i = if index < 0 {
        count.checked_sub(index.unsigned_abs())?
    } else {
        index as usize - 1
    };
    (i < count).then_some(i)
}

fn nonzero_area(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> bool {
    (0..3).any(|i| {
        let j = (i + 1) % 3;
        (b[i] - a[i]) * (c[j] - a[j]) != (b[j] - a[j]) * (c[i] - a[i])
    })
}

pub fn parse(bytes: &[u8]) -> Option<Mesh> {
    let text = std::str::from_utf8(bytes).ok()?;
    if text.contains('\0') {
        return None;
    }
    let mut vertices = Vec::new();
    let mut faces = Vec::new();
    for line in text.lines() {
        if line.len() > 4096 {
            return None;
        }
        let mut tokens = line.split('#').next()?.split_ascii_whitespace();
        match tokens.next() {
            None | Some("o" | "g" | "s" | "vt" | "vn" | "mtllib" | "usemtl") => continue,
            Some("v") => {
                if vertices.len() >= VERTICES {
                    return None;
                }
                let mut vertex = [0.; 3];
                for v in &mut vertex {
                    *v = tokens
                        .next()?
                        .parse::<f64>()
                        .ok()
                        .filter(|n| n.is_finite() && n.abs() <= 1e6)?;
                }
                if tokens.next().is_some() {
                    return None;
                }
                vertices.push(vertex);
            }
            Some("f") => {
                if faces.len() >= FACES {
                    return None;
                }
                let mut face = Vec::with_capacity(4);
                for token in tokens {
                    let i = index(token, vertices.len())?;
                    if face.len() >= 4 {
                        return None;
                    }
                    face.push(i);
                }
                faces.push(face);
            }
            Some(_) => return None,
        }
    }
    checked(vertices, faces)
}

pub fn checked(vertices: Vec<[f64; 3]>, mut faces: Vec<Vec<usize>>) -> Option<Mesh> {
    if vertices.len() > VERTICES
        || faces.len() > FACES
        || faces.is_empty()
        || vertices
            .iter()
            .flatten()
            .any(|v| !v.is_finite() || v.abs() > 1e6)
    {
        return None;
    }
    for face in &faces {
        if !(3..=4).contains(&face.len())
            || face
                .iter()
                .enumerate()
                .any(|(n, i)| *i >= vertices.len() || face[..n].contains(i))
            || !face[1..]
                .windows(2)
                .all(|p| nonzero_area(vertices[face[0]], vertices[p[0]], vertices[p[1]]))
        {
            return None;
        }
    }
    // Exclude unreferenced vertices from framing and limits. Compact indices
    // instead of passing unused points to Blender.
    let mut used = vec![false; vertices.len()];
    for &i in faces.iter().flatten() {
        used[i] = true;
    }
    let mut indices = vec![0; vertices.len()];
    let mut compact = Vec::new();
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for (i, vertex) in vertices.into_iter().enumerate().filter(|(i, _)| used[*i]) {
        for d in 0..3 {
            lo[d] = lo[d].min(vertex[d]);
            hi[d] = hi[d].max(vertex[d]);
        }
        indices[i] = compact.len();
        compact.push(vertex);
    }
    for i in faces.iter_mut().flatten() {
        *i = indices[*i];
    }
    let extent = std::array::from_fn(|d| hi[d] - lo[d]);
    if extent.iter().any(|v| *v < 1e-8) {
        return None;
    }
    Some(Mesh {
        vertices: compact,
        faces,
        extent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_geometry_and_resolves_relative_indices_without_loading_materials() {
        let src=b"# model\nmtllib ./private.mtl\no Product\nusemtl Custom\nv 0 0 0\nv 1 0 0\nv 1 2 0\nv 0 2 0\nv 0 0 3\nf 1/5/2 2/4/3 3/2/1 4/2/3\nf -5//1 -4//2 -1//3\n";
        let mesh = parse(src).unwrap();
        assert_eq!(mesh.vertices.len(), 5);
        assert_eq!(mesh.faces, [vec![0, 1, 2, 3], vec![0, 1, 4]]);
        assert_eq!(mesh.extent, [1., 2., 3.]);
    }

    #[test]
    fn rechecks_serialized_numeric_meshes_before_executing_blender() {
        let vertices = vec![[0., 0., 0.], [0., 2., 0.], [2., 0., 0.], [0., 0., 1.]];
        assert!(checked(vertices.clone(), vec![vec![0, 1, 2], vec![0, 1, 3]]).is_some());
        for invalid in [vec![1, 2, 4], vec![1, 2, 3, 4, 5], vec![1, 2, 1], vec![]] {
            assert!(checked(vertices.clone(), vec![invalid, vec![0, 1, 3]]).is_none());
        }
        let mut bad = vertices;
        bad[1][0] = f64::INFINITY;
        assert!(checked(bad, vec![vec![0, 1, 2], vec![0, 1, 3]]).is_none());
    }

    #[test]
    fn refuses_bad_vertices_indices_degenerate_faces_and_commands() {
        for extra in [
            "v NaN 0 0",
            "v 1e99 0 2",
            "v 0 inf 1",
            "v 0 0",
            "f 1 2 9",
            "f 1 2 0",
            "f 1 2 -6",
            "f 1 1 3",
            "f 1 2 4",
            "f 1 2 3 4 5",
            "f 1/other 2 3",
            "call ../../x",
            "csh calc",
            "python evil()",
            "\0",
        ] {
            let src =
                format!("v 0 0 0\nv 1 0 0\nv 0 1 0\nv 3 0 0\nv 0 0 2\nf 1 2 3\nf 2 4 5\n{extra}\n");
            assert!(parse(src.as_bytes()).is_none(), "accepted {extra}");
        }
        assert!(parse(b"BLENDER-v4050").is_none());
        assert!(parse(b"").is_none());
        assert!(parse(b"v 1 2 3\n").is_none());
        assert!(parse(format!("{}\nf 1 2 3", "v 0 0 0\n".repeat(60_001)).as_bytes()).is_none());
    }
}
