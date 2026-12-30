fn header(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.strip_suffix(']')
}

fn name(line: &str) -> Option<&str> {
    let line = line.trim_start();

    if line.starts_with(['#', ';']) { None } else { line.split_once('=').map(|(name, _)| name.trim()) }
}

pub fn get(text: &str, section: &str, key: &str) -> Option<String> {
    let mut now = "";

    for line in text.lines() {
        if let Some(other) = header(line) {
            now = other;
        } else if now == section && name(line) == Some(key) {
            return line.split_once('=').map(|(_, value)| String::from(value.trim()));
        }
    }

    None
}

pub fn with(text: &str, section: &str, key: &str, value: Option<&str>) -> String {
    let gap = if section.is_empty() { " = " } else { "=" };

    let mut lines: Vec<String> = text.lines().map(String::from).collect();

    let start = if section.is_empty() { Some(0) } else { lines.iter().position(|line| header(line) == Some(section)).map(|place| place + 1) };

    let Some(start) = start else {
        let Some(value) = value else {
            return String::from(text);
        };

        let apart = if text.trim().is_empty() { "" } else if text.ends_with('\n') { "\n" } else { "\n\n" };

        return format!("{text}{apart}[{section}]\n{key}{gap}{value}\n");
    };

    let end = lines[start..].iter().position(|line| header(line).is_some()).map_or(lines.len(), |place| start + place);
    let known = (start..end).find(|place| name(&lines[*place]) == Some(key));

    match (known, value) {
        (Some(place), Some(value)) => lines[place] = format!("{key}{gap}{value}"),
        (Some(place), None) => drop(lines.remove(place)),
        (None, Some(value)) => {
            let last = (start..end).rev().find(|place| !lines[*place].trim().is_empty()).map_or(start, |place| place + 1);

            lines.insert(last, format!("{key}{gap}{value}"));
        }
        (None, None) => return String::from(text),
    }

    let mut text = lines.join("\n");

    if !text.is_empty() {
        text.push('\n');
    }

    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_value_changes_and_the_rest_stays() {
        let text = "# mine\n[General]\nA=1\nB=2\n\n[Other]\nA=3\n";

        assert_eq!(get(text, "Other", "A").as_deref(), Some("3"));
        assert_eq!(get(text, "Other", "B"), None);

        assert_eq!(with(text, "General", "A", Some("9")), text.replace("A=1", "A=9"));
        assert_eq!(with(text, "General", "C", Some("4")), text.replace("B=2\n", "B=2\nC=4\n"));
        assert_eq!(with(text, "New", "X", Some("y")), format!("{text}\n[New]\nX=y\n"));
        assert_eq!(with(&with(text, "General", "C", Some("4")), "General", "C", None), text);
        assert_eq!(with(text, "New", "X", None), text);
        assert_eq!(with("", "New", "X", Some("y")), "[New]\nX=y\n");
        assert_eq!(with("#? v\ncolor = \"a\"\n", "", "color", Some("\"b\"")), "#? v\ncolor = \"b\"\n");
        assert_eq!(with("", "", "color", Some("b")), "color = b\n");
    }
}
