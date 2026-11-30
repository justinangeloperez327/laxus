//! Model factories for tests and seeders.

#[allow(unused_imports)]
use super::*;

/// Builds fake model instances for tests and seeders.
pub trait Factory: Model {
    fn definition(faker: &mut Faker) -> Self;

    fn factory() -> FactoryBuilder<Self> {
        FactoryBuilder {
            count: 1,
            states: vec![],
        }
    }
}

pub(super) type State<M> = Box<dyn Fn(&mut M, usize) + Send + Sync>;

/// Configures how many models to build and how to customise them.
pub struct FactoryBuilder<M> {
    count: usize,
    states: Vec<State<M>>,
}

impl<M: Factory> FactoryBuilder<M> {
    pub fn count(mut self, n: usize) -> Self {
        self.count = n;
        self
    }

    /// Overrides attributes: `.state(|p| p.published = true)`.
    pub fn state(mut self, f: impl Fn(&mut M) + Send + Sync + 'static) -> Self {
        self.states.push(Box::new(move |m, _| f(m)));
        self
    }

    /// Like `state`, also receiving the model's index.
    pub fn sequence(mut self, f: impl Fn(&mut M, usize) + Send + Sync + 'static) -> Self {
        self.states.push(Box::new(f));
        self
    }

    /// Builds models without saving them.
    pub fn make(&self) -> Vec<M> {
        let mut faker = Faker::new();
        (0..self.count)
            .map(|i| {
                let mut m = M::definition(&mut faker);
                for s in &self.states {
                    s(&mut m, i);
                }
                m
            })
            .collect()
    }

    /// Builds and saves models.
    pub async fn create(&self, db: &Db) -> Result<Vec<M>> {
        let mut out = vec![];
        for mut m in self.make() {
            m.save(db).await?;
            out.push(m);
        }
        Ok(out)
    }

    /// Builds and saves a single model.
    pub async fn create_one(&self, db: &Db) -> Result<M> {
        let mut m = self
            .make()
            .into_iter()
            .next()
            .ok_or_else(|| Error::msg("factory count is 0"))?;
        m.save(db).await?;
        Ok(m)
    }
}
