//! Eager loading relations without N+1 queries.

#[allow(unused_imports)]
use super::*;

/// Loads children for many parents with a single `WHERE fk IN (...)` query.
/// Returns one `Vec` per parent, in order.
pub async fn load_many<P: Model, C: Model>(
    db: &Db,
    parents: &[P],
    foreign_key: &str,
) -> Result<Vec<Vec<C>>> {
    if parents.is_empty() {
        return Ok(vec![]);
    }
    let keys: Vec<Value> = parents.iter().map(|p| p.key()).collect();
    let children = C::query(db)
        .where_in(&format!("{}.{foreign_key}", C::TABLE), keys)
        .get()
        .await?;
    let mut by_key: HashMap<String, Vec<C>> = HashMap::new();
    for c in children {
        by_key
            .entry(c.column(foreign_key).key_string())
            .or_default()
            .push(c);
    }
    Ok(parents
        .iter()
        .map(|p| by_key.remove(&p.key().key_string()).unwrap_or_default())
        .collect())
}

/// Loads the owner of each child with a single query. Returns one `Option` per child.
pub async fn load_belongs_to<C: Model, O: Model + Clone>(
    db: &Db,
    children: &[C],
    foreign_key: &str,
) -> Result<Vec<Option<O>>> {
    if children.is_empty() {
        return Ok(vec![]);
    }
    let mut keys: Vec<Value> = children
        .iter()
        .map(|c| c.column(foreign_key))
        .filter(|v| !v.is_null())
        .collect();
    keys.dedup();
    let owners = O::query(db).find_many(keys).await?;
    let by_key: HashMap<String, O> = owners
        .into_iter()
        .map(|o| (o.key().key_string(), o))
        .collect();
    Ok(children
        .iter()
        .map(|c| by_key.get(&c.column(foreign_key).key_string()).cloned())
        .collect())
}
