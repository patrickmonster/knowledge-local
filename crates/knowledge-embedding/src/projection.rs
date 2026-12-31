use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

const CURRENT: &str = "json_extract(payload,'$.document_id') IS NULL OR
    json_extract(payload,'$.revision') = ?3 ->> json_extract(payload,'$.document_id')";

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn normalize(vector: &mut [f64]) -> bool {
    let norm = dot(vector, vector).sqrt();
    if norm <= 1e-12 || !norm.is_finite() {
        return false;
    }
    for value in vector {
        *value /= norm;
    }
    true
}

fn decode(bytes: Vec<u8>) -> Vec<f64> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b) as f64)
        .collect()
}

fn pca(mut vectors: Vec<Vec<f64>>, dimensions: usize) -> (Vec<Vec<f64>>, Vec<f64>) {
    let mut points = vec![vec![0.0; dimensions]; vectors.len()];
    let Some(width) = vectors.first().map(Vec::len) else {
        return (points, vec![0.0; dimensions]);
    };
    for j in 0..width {
        let mean = vectors.iter().map(|v| v[j]).sum::<f64>() / vectors.len() as f64;
        for vector in &mut vectors {
            vector[j] -= mean;
        }
    }
    let total = vectors.iter().map(|v| dot(v, v)).sum::<f64>();
    // Power iteration on the implicit covariance matrix, with residual deflation.
    for axis in 0..dimensions {
        let Some(mut direction) = vectors
            .iter()
            .max_by(|a, b| dot(a, a).total_cmp(&dot(b, b)))
            .cloned()
        else {
            break;
        };
        if !normalize(&mut direction) {
            break;
        }
        for _ in 0..40 {
            let mut next = vec![0.0; width];
            for vector in &vectors {
                let weight = dot(vector, &direction);
                for (value, &feature) in next.iter_mut().zip(vector) {
                    *value += weight * feature;
                }
            }
            if !normalize(&mut next) {
                break;
            }
            let converged = dot(&next, &direction).abs() > 0.999999;
            direction = next;
            if converged {
                break;
            }
        }
        for (vector, point) in vectors.iter_mut().zip(&mut points) {
            let coordinate = dot(vector, &direction);
            point[axis] = coordinate;
            for (value, feature) in vector.iter_mut().zip(&direction) {
                *value -= coordinate * feature;
            }
        }
    }
    let explained = (0..dimensions)
        .map(|axis| {
            if total > 0.0 {
                (points.iter().map(|point| point[axis].powi(2)).sum::<f64>() / total)
                    .clamp(0.0, 1.0)
            } else {
                0.0
            }
        })
        .collect();
    (points, explained)
}

pub(super) fn inspect(db: &Connection, op: &str, args: Value) -> Result<Value> {
    let project = args["project_id"].as_str().context("프로젝트 누락")?;
    let revisions = args["revisions"].to_string();
    let limit = args["limit"].as_u64().unwrap_or(250).clamp(1, 500) as i64;
    if op == "vector_neighbors" {
        let id = args["id"].as_str().context("청크 누락")?;
        let source: String = db.query_row(
            &format!("SELECT payload FROM vectors WHERE project=?1 AND id=?2 AND ({CURRENT})"),
            params![project, id, revisions],
            |row| row.get(0),
        )?;
        let mut stmt = db.prepare(&format!(
            "WITH current_vectors AS (
            SELECT id,payload,embedding FROM vectors WHERE project=?1 AND ({CURRENT})
        ) SELECT other.payload,1-vec_distance_cosine(other.embedding, selected.embedding)
            AS similarity FROM current_vectors other JOIN current_vectors selected ON selected.id=?2
            WHERE other.id<>?2 ORDER BY similarity DESC,other.id LIMIT ?4"
        ))?;
        let mut rows = stmt.query(params![project, id, revisions, limit.min(30)])?;
        let mut neighbors = Vec::new();
        while let Some(row) = rows.next()? {
            let mut payload: Value = serde_json::from_str(&row.get::<_, String>(0)?)?;
            payload["similarity"] = json!(row.get::<_, f64>(1)?);
            neighbors.push(payload);
        }
        return Ok(json!({"chunk":serde_json::from_str::<Value>(&source)?,"neighbors":neighbors}));
    }
    if op == "vector_suggestions" {
        let mut stmt = db.prepare(&format!(
            "SELECT json_extract(payload,'$.document_id'),embedding FROM vectors
            WHERE project=?1 AND json_extract(payload,'$.document_id') IS NOT NULL AND ({CURRENT}) ORDER BY id",
        ))?;
        let mut rows = stmt.query(params![project, Value::Null.to_string(), revisions])?;
        let mut means = BTreeMap::<String, Vec<f64>>::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let vector = decode(row.get(1)?);
            let mean = means.entry(id).or_insert_with(|| vec![0.0; vector.len()]);
            for (total, value) in mean.iter_mut().zip(vector) {
                *total += value;
            }
        }
        let means: Vec<_> = means
            .into_iter()
            .filter_map(|(id, mut vector)| normalize(&mut vector).then_some((id, vector)))
            .collect();
        let minimum = args["min_similarity"]
            .as_f64()
            .unwrap_or(0.8)
            .clamp(0.5, 0.99);
        let mut pairs = Vec::new();
        let excluded: HashSet<_> = args["edges"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|edge| Some((edge["source"].as_str()?, edge["target"].as_str()?)))
            .collect();
        for (i, (a, av)) in means.iter().enumerate() {
            for (b, bv) in means.iter().skip(i + 1) {
                if excluded.contains(&(a.as_str(), b.as_str()))
                    || excluded.contains(&(b.as_str(), a.as_str()))
                {
                    continue;
                }
                let similarity = dot(av, bv).clamp(-1.0, 1.0);
                if similarity >= minimum {
                    pairs.push((a, b, similarity));
                }
            }
        }
        pairs.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(b.0)).then(a.1.cmp(b.1)));
        let mut counts = BTreeMap::new();
        let suggestions: Vec<_> = pairs
            .into_iter()
            .filter_map(|(a, b, similarity)| {
                if counts.get(a).copied().unwrap_or(0) >= 3
                    || counts.get(b).copied().unwrap_or(0) >= 3
                {
                    return None;
                }
                *counts.entry(a).or_insert(0) += 1;
                *counts.entry(b).or_insert(0) += 1;
                Some(json!({"source":a,"target":b,"similarity":similarity}))
            })
            .take(200)
            .collect();
        return Ok(json!({"suggestions":suggestions,"embedded":means.len(),"model":"bge-m3"}));
    }
    let dimensions = if args["dimensions"] == 3 { 3 } else { 2 };
    let total: i64 = db.query_row(
        &format!("SELECT count(*) FROM vectors WHERE project=?1 AND ({CURRENT})"),
        params![project, limit, revisions],
        |row| row.get(0),
    )?;
    let mut stmt = db.prepare(&format!(
        "SELECT payload,embedding FROM vectors WHERE project=?1
        AND ({CURRENT}) ORDER BY id LIMIT ?2"
    ))?;
    let mut rows = stmt.query(params![project, limit, revisions])?;
    let mut points = Vec::new();
    let mut vectors = Vec::new();
    while let Some(row) = rows.next()? {
        let mut item: Value = serde_json::from_str(&row.get::<_, String>(0)?)?;
        item["body"] = Value::Null;
        points.push(item);
        vectors.push(decode(row.get(1)?));
    }
    let (coordinates, explained) = pca(vectors, dimensions);
    for (item, coordinates) in points.iter_mut().zip(coordinates) {
        item["coordinates"] = json!(coordinates);
    }
    Ok(
        json!({"points":points,"dimensions":dimensions,"total":total,"model":"bge-m3","explained_variance":explained}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inspection_uses_only_current_project_chunks() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut vectors = crate::Vectors::open(root.path(), root.path().join("unused"))?;
        for (project, id, revision, vector) in [
            ("one", "a", 2, [1.0f32, 0.0]),
            ("one", "b", 1, [0.9, 0.1]),
            ("one", "stale", 1, [1.0, 0.0]),
            ("two", "outside", 1, [1.0, 0.0]),
        ] {
            let blob: Vec<_> = vector.iter().flat_map(|v| v.to_le_bytes()).collect();
            vectors.conn.execute("INSERT INTO vectors VALUES(?1,?2,'hash',?3,?4)",params![
                project,id,json!({"id":id,"title":id,"document_id":id,"body":"passage","revision":revision}).to_string(),blob
            ])?;
        }
        let args =
            json!({"project_id":"one","id":"a","revisions":{"a":2,"b":1,"stale":2},"dimensions":3});
        let plot = vectors.invoke("vector_projection", args.clone())?;
        assert_eq!(plot["total"], 2);
        assert_eq!(plot["points"].as_array().unwrap().len(), 2);
        let detail = vectors.invoke("vector_neighbors", args.clone())?;
        assert_eq!(detail["chunk"]["body"], "passage");
        assert_eq!(detail["neighbors"].as_array().unwrap().len(), 1);
        assert_eq!(detail["neighbors"][0]["id"], "b");
        assert!(detail["neighbors"][0]["similarity"].as_f64().unwrap() > 0.9);
        let suggestions = vectors.invoke("vector_suggestions", args)?;
        assert_eq!(suggestions["embedded"], 2);
        assert_eq!(suggestions["suggestions"][0]["target"], "b");
        Ok(())
    }

    #[test]
    fn projects_centered_points_in_variance_order() {
        let (points, explained) = pca(
            vec![vec![-5., 0.], vec![5., 0.], vec![0., 1.], vec![0., -1.]],
            3,
        );
        assert!((explained[0] - 50.0 / 52.0).abs() < 1e-8);
        assert!((points[0][0].abs() - 5.).abs() < 1e-8);
        assert!(points[2][0].abs() < 1e-8);
        assert!((points[2][1].abs() - 1.).abs() < 1e-8);
        assert!(points.iter().all(|point| point[2].abs() < 1e-8));
    }
}
