//! A small fake-data generator for factories and seeders.

use rand::Rng;
use rand::seq::SliceRandom;

const FIRST: &[&str] = &[
    "Ava", "Liam", "Noah", "Emma", "Olivia", "Mia", "Lucas", "Ethan", "Sofia", "Amara", "Kenji",
    "Priya", "Mateo", "Zara", "Ivan", "Leila", "Omar", "Hana", "Diego", "Nia",
];
const LAST: &[&str] = &[
    "Santos", "Reyes", "Garcia", "Smith", "Nguyen", "Kim", "Patel", "Okafor", "Müller", "Rossi",
    "Silva", "Cohen", "Tanaka", "Haddad", "Novak", "Dubois", "Larsen", "Mendoza", "Ali", "Brown",
];
const WORDS: &[&str] = &[
    "lorem",
    "ipsum",
    "dolor",
    "sit",
    "amet",
    "consectetur",
    "adipiscing",
    "elit",
    "sed",
    "do",
    "eiusmod",
    "tempor",
    "incididunt",
    "ut",
    "labore",
    "et",
    "dolore",
    "magna",
    "aliqua",
    "enim",
    "minim",
    "veniam",
    "quis",
    "nostrud",
    "exercitation",
    "ullamco",
    "laboris",
    "nisi",
    "aliquip",
    "commodo",
];
const DOMAINS: &[&str] = &["example.com", "example.org", "example.net"];

/// Random data generator. Emails are unique within one `Faker`.
pub struct Faker {
    rng: rand::rngs::ThreadRng,
    seq: u64,
}

impl Default for Faker {
    fn default() -> Self {
        Self::new()
    }
}

impl Faker {
    pub fn new() -> Self {
        Self {
            rng: rand::thread_rng(),
            seq: 0,
        }
    }

    fn pick(&mut self, list: &[&str]) -> String {
        list.choose(&mut self.rng)
            .map(|s| s.to_string())
            .unwrap_or_default()
    }

    pub fn first_name(&mut self) -> String {
        self.pick(FIRST)
    }

    pub fn last_name(&mut self) -> String {
        self.pick(LAST)
    }

    pub fn name(&mut self) -> String {
        format!("{} {}", self.first_name(), self.last_name())
    }

    /// A unique email address.
    pub fn email(&mut self) -> String {
        self.seq += 1;
        let user = self.first_name().to_lowercase();
        let n: u32 = self.rng.gen_range(1000..9999);
        let domain = self.pick(DOMAINS);
        format!("{user}.{n}{}@{domain}", self.seq)
    }

    pub fn word(&mut self) -> String {
        self.pick(WORDS)
    }

    pub fn words(&mut self, n: usize) -> String {
        (0..n).map(|_| self.word()).collect::<Vec<_>>().join(" ")
    }

    /// A capitalised sentence of 4–10 words ending in a period.
    pub fn sentence(&mut self) -> String {
        let n = self.rng.gen_range(4..=10);
        let mut s = self.words(n);
        if let Some(first) = s.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        s.push('.');
        s
    }

    pub fn paragraph(&mut self) -> String {
        let n = self.rng.gen_range(3..=6);
        (0..n)
            .map(|_| self.sentence())
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn number(&mut self, min: i64, max: i64) -> i64 {
        self.rng.gen_range(min..=max)
    }

    pub fn boolean(&mut self) -> bool {
        self.rng.gen_bool(0.5)
    }

    pub fn uuid(&mut self) -> String {
        uuid::Uuid::new_v4().to_string()
    }

    /// URL-friendly slug of a few words.
    pub fn slug(&mut self) -> String {
        let n = self.rng.gen_range(2..=4);
        self.words(n).replace(' ', "-")
    }

    /// A random element.
    ///
    /// # Panics
    /// If `items` is empty.
    #[allow(clippy::expect_used)]
    pub fn element<T: Clone>(&mut self, items: &[T]) -> T {
        items
            .choose(&mut self.rng)
            .expect("Faker::element needs a non-empty slice")
            .clone()
    }
}
