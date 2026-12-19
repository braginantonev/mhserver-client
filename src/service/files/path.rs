#[derive(Clone, PartialEq, Eq)]
pub struct ServerPath {
    buff: Vec<String>,
}

impl ServerPath {
    pub fn new(inner: Vec<String>) -> Self {
        Self { buff: inner }
    }

    /// Push an element to end
    pub fn push(&mut self, path: &str) {
        self.buff.push(path.to_owned());
    }

    /// Remove the last element
    pub fn pop(&mut self) -> Option<String> {
        self.buff.pop()
    }

    /// Return a previous path with appended element
    pub fn with(mut self, element: &str) -> Self {
        self.buff.push(element.to_owned());
        self
    }

    /// Return a previous path with changed last element to value. If path is empty (root), working like with()
    pub fn with_replace(mut self, element: &str) -> Self {
        if self.count() == 0 {
            return self.with(element);
        }

        let last = self.buff.len()-1;
        self.buff[last] = element.to_owned();
        self
    }

    pub fn count(&self) -> usize {
        self.buff.len()
    }

    pub fn is_root(&self) -> bool {
        self.count() == 0
    }

    pub fn last(&self) -> Option<&String> {
        self.buff.last()
    }

    pub fn master(&self) -> Option<Self> {
        if self.is_root() {
            return None;
        }

        Some(ServerPath::new(self.buff[..self.buff.len()-1].to_vec()))
    }

    pub fn file_in_master(&self, master: ServerPath) -> bool {
        self.buff[..self.buff.len()-1] == master.buff
    }
}

impl From<String> for ServerPath {
    fn from(value: String) -> Self {
        Self { buff: value.split(std::path::MAIN_SEPARATOR).map(|s| s.to_owned()).collect() }
    }
}

impl Default for ServerPath {
    fn default() -> Self {
        Self { buff: Vec::new() }
    }
}

impl ToString for ServerPath {
    fn to_string(&self) -> String {
        let cap: usize = self.buff.iter().map(|s| s.len()).sum();

        if cap == 0 {
            return String::from('/')
        }

        let mut s = String::with_capacity(cap + self.count() + 1);
        for element in &self.buff {
            s.push_str(element);
            s.push('/');
        }
        s
    }
}

impl Into<String> for ServerPath {
    fn into(self) -> String {
        self.to_string()
    }
}

impl Into<Vec<String>> for ServerPath {
    fn into(self) -> Vec<String> {
        self.buff
    }
}

// From 3.x requires
pub fn dirpath_is_correct(target: &str) -> bool {
    !target.is_empty() && !target.contains("..")
}

// From 3.x requires
pub fn filepath_is_correct(target: &str) -> bool {
    !target.is_empty() && !target.contains('/') && target.len() < 75
}