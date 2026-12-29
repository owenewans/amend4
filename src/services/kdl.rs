//! Reads KDL, the language of niri's configuration, as far as it takes to look something up in it.

/// A line of it, with everything in its brackets.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    pub name: String,
    pub values: Vec<String>,
    /// Those with a name and an equals sign before them.
    pub named: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Node {
    pub fn first(&self) -> &str {
        self.values.first().map_or("", String::as_str)
    }

    pub fn named(&self, name: &str) -> Option<&str> {
        self.named.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str())
    }

    /// The last one counts, as with everything that is said twice.
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().rfind(|child| child.name == name)
    }
}

pub fn read(text: &str) -> Vec<Node> {
    let mut reader = Reader { letters: text.chars().collect(), at: 0 };
    let mut nodes = Vec::new();

    // a bracket too many ends a part of it early, and the rest still counts
    while reader.peek().is_some() {
        nodes.extend(reader.nodes());
    }

    nodes
}

struct Reader {
    letters: Vec<char>,
    at: usize,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.letters.get(self.at).copied()
    }

    fn eat(&mut self, text: &str) -> bool {
        let there = text.chars().enumerate().all(|(index, letter)| self.letters.get(self.at + index) == Some(&letter));

        if there {
            self.at += text.chars().count();
        }

        there
    }

    fn to_line_end(&mut self) {
        while self.peek().is_some_and(|letter| letter != '\n') {
            self.at += 1;
        }
    }

    /// Goes past spaces and comments, and past the ends of lines when those do not matter.
    fn blank(&mut self, lines: bool) {
        loop {
            if self.eat("//") {
                self.to_line_end();
            } else if self.eat("/*") {
                let mut depth = 1;

                while depth > 0 && self.peek().is_some() {
                    match () {
                        () if self.eat("/*") => depth += 1,
                        () if self.eat("*/") => depth -= 1,
                        () => self.at += 1,
                    }
                }
            } else if !lines && self.eat("\\") {
                self.to_line_end();
                self.eat("\n");
            } else {
                match self.peek() {
                    Some('\n' | ';') if !lines => return,
                    Some(letter) if letter.is_whitespace() || letter == ';' => self.at += 1,
                    _ => return,
                }
            }
        }
    }

    fn nodes(&mut self) -> Vec<Node> {
        let mut nodes = Vec::new();

        loop {
            self.blank(true);

            let left_out = self.eat("/-");

            if left_out {
                self.blank(true);
            }

            match self.peek() {
                None => return nodes,
                Some('}') => {
                    self.at += 1;

                    return nodes;
                }
                Some(_) => {}
            }

            let node = self.node();

            if !left_out {
                nodes.push(node);
            }
        }
    }

    fn node(&mut self) -> Node {
        let mut node = Node { name: self.word(), ..Default::default() };

        loop {
            self.blank(false);

            let left_out = self.eat("/-");

            if left_out {
                self.blank(false);
            }

            match self.peek() {
                None | Some('\n' | ';' | '}') => return node,
                Some('{') => {
                    self.at += 1;

                    let children = self.nodes();

                    if !left_out {
                        node.children = children;
                    }
                }
                Some(_) => {
                    let word = self.word();

                    let value = self.eat("=").then(|| self.word());

                    match value {
                        _ if left_out => {}
                        Some(value) => node.named.push((word, value)),
                        None => node.values.push(word),
                    }
                }
            }
        }
    }

    /// A name, a number or a text. Always goes on by at least one letter.
    fn word(&mut self) -> String {
        // what kind of value it is
        if self.eat("(") {
            while self.peek().is_some_and(|letter| letter != ')') {
                self.at += 1;
            }

            self.at += 1;
        }

        if self.eat("\"") {
            return self.quoted();
        }

        if let Some(marks) = self.raw() {
            let end = format!("\"{}", "#".repeat(marks));
            let from = self.at;

            while self.peek().is_some() {
                let until = self.at;

                if self.eat(&end) {
                    return self.letters[from..until].iter().collect();
                }

                self.at += 1;
            }

            return self.letters[from..].iter().collect();
        }

        let from = self.at;

        while self.peek().is_some_and(|letter| !letter.is_whitespace() && !"{};=\"(".contains(letter)) {
            self.at += 1;
        }

        if self.at == from {
            self.at += 1;

            return String::new();
        }

        self.letters[from..self.at].iter().collect()
    }

    /// Whether a text begins here that means every letter as it is, and how many marks it ends with.
    fn raw(&mut self) -> Option<usize> {
        let marks = self.letters.get(self.at..)?.strip_prefix(&['r'])?.iter().take_while(|letter| **letter == '#').count();

        if self.letters.get(self.at + 1 + marks) != Some(&'"') {
            return None;
        }

        self.at += marks + 2;

        Some(marks)
    }

    fn quoted(&mut self) -> String {
        let mut text = String::new();

        while let Some(letter) = self.peek() {
            self.at += 1;

            match letter {
                '"' => return text,
                '\\' => {
                    let Some(escaped) = self.peek() else {
                        return text;
                    };

                    self.at += 1;

                    text.push(match escaped {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        other => other,
                    });
                }
                _ => text.push(letter),
            }
        }

        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_niri_writes_is_read() {
        let nodes = read(
            r##"
// a comment { with brackets
input { keyboard { xkb { layout "us,ru"; }; numlock; } }

/* one /* in */ another */
layout {
    gaps 16 // beside
    border { off; width 4; }
    /- background-color "red"
    background-color "transparent"
}
window-rule {
    match app-id=r#"^org\.wezfurlong\.wezterm$"# title="a \"b\""
    /-opacity 0.5
    default-column-width {}
}
binds { Mod+Shift+Slash { show-hotkey-overlay; }
  Mod+T hotkey-overlay-title="Open" { spawn "foot" "-e" \
     "fish"; } }
"##,
        );

        let names: Vec<&str> = nodes.iter().map(|node| node.name.as_str()).collect();

        assert_eq!(names, ["input", "layout", "window-rule", "binds"]);

        let xkb = nodes[0].child("keyboard").and_then(|keyboard| keyboard.child("xkb")).unwrap();

        assert_eq!(xkb.child("layout").unwrap().first(), "us,ru");
        assert_eq!(nodes[1].child("background-color").unwrap().first(), "transparent");
        assert_eq!(nodes[1].child("border").unwrap().child("width").unwrap().first(), "4");

        let rule = nodes[2].child("match").unwrap();

        assert_eq!((rule.named("app-id"), rule.named("title")), (Some(r"^org\.wezfurlong\.wezterm$"), Some("a \"b\"")));
        assert!(nodes[2].child("opacity").is_none());

        let bind = nodes[3].child("Mod+T").unwrap();

        assert_eq!(bind.child("spawn").unwrap().values, ["foot", "-e", "fish"]);
    }

    #[test]
    fn what_is_broken_does_not_hang() {
        for text in ["}", "a {", "a \"", "= =", "}}} b", "a r#\"x", "(", "/-", "a \\", "/*", "\\", "a (b"] {
            read(text);
        }

        assert_eq!(read("} b 1")[0].first(), "1");
    }
}
