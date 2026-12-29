//! Puts the WGSL of a shader variant together from its files.
//!
//! Each of these stands on a line of its own:
//! - `#ifdef NAME`, `#ifndef NAME`, `#else` and `#endif` keep or drop lines.
//! - `#import file.wgsl` adds another file, once however often it is imported.
//!   Files that import each other in a circle are refused.

/// Builds the variant of `file` for which `defined` tells the names that hold.
/// `read` gives the text of a file.
///
/// The files are part of the program, so a mistake in them panics.
pub(super) fn build_shader_source<'a>(
    file: &'a str,
    read: &dyn Fn(&str) -> &'a str,
    defined: &dyn Fn(&str) -> bool,
) -> String {
    let mut files = Files {
        read,
        defined,
        open: Vec::new(),
        added: Vec::new(),
        out: String::new(),
    };
    files.add(file);
    files.out
}

struct Files<'a, 'f> {
    read: &'f dyn Fn(&str) -> &'a str,
    defined: &'f dyn Fn(&str) -> bool,
    /// The file being added, after those that led to it.
    open: Vec<&'a str>,
    /// Files added together with all they import.
    added: Vec<&'a str>,
    out: String,
}

impl<'a> Files<'a, '_> {
    fn add(&mut self, file: &'a str) {
        if self.added.contains(&file) {
            return;
        }
        let circle = self.open.contains(&file);
        self.open.push(file);
        if circle {
            panic!("shaders import each other: {}", self.open.join(" -> "));
        }
        // WGSL does not care about the order of declarations. Imports go
        // below the file, so its lines keep their numbers in errors.
        for import in self.add_lines(file) {
            self.add(import);
        }
        self.open.pop();
        self.added.push(file);
    }

    /// Adds the lines of `file` and returns what it imports. Lines left out
    /// stay as empty ones.
    fn add_lines(&mut self, file: &str) -> Vec<&'a str> {
        let mut imports = Vec::new();
        // Whether each open `#ifdef` or `#ifndef` keeps its lines.
        let mut kept = Vec::new();
        for (index, line) in (self.read)(file).lines().enumerate() {
            let mut words = line.split_whitespace();
            match (words.next(), words.next(), words.next()) {
                (Some("#ifdef"), Some(name), None) => kept.push((self.defined)(name)),
                (Some("#ifndef"), Some(name), None) => kept.push(!(self.defined)(name)),
                (Some("#else"), None, None) if !kept.is_empty() => {
                    let last = kept.len() - 1;
                    kept[last] = !kept[last];
                }
                (Some("#endif"), None, None) if !kept.is_empty() => {
                    kept.pop();
                }
                (Some("#import"), Some(name), None) => {
                    if kept.iter().all(|kept| *kept) {
                        imports.push(name);
                    }
                }
                (Some(word), ..) if word.starts_with('#') => {
                    panic!("{file}:{}: unexpected `{}`", index + 1, line.trim())
                }
                _ if kept.iter().all(|kept| *kept) => self.out.push_str(line),
                _ => {}
            }
            self.out.push('\n');
        }
        assert!(kept.is_empty(), "{file}: missing #endif");
        imports
    }
}

#[cfg(test)]
mod tests;
