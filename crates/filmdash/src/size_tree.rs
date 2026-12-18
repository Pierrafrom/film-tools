//! The size tree of a folder: the model behind the tree view and
//! `filmdash tree` (spec 004 R9, R11), in the format `show-films` printed.

use std::cmp::Reverse;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;
use std::time::SystemTime;

const BYTES_PER_UNIT: f64 = 1024.0;
const SIZE_UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
const DATE_FORMAT: &str = "%Y-%m-%d %H:%M";
const BRANCH: &str = "├── ";
const LAST_BRANCH: &str = "└── ";
const PIPE: &str = "│   ";
const BLANK: &str = "    ";
const FOLDER_SUFFIX: char = '\\';

/// A file or folder with its total size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// The entry name (the full path for the root).
    pub name: String,
    /// Bytes, the sum of the contents for a folder.
    pub size: u64,
    /// Last modification time.
    pub modified: SystemTime,
    /// The children of a folder; `None` for a file or a link.
    pub children: Option<Vec<Self>>,
}

impl Node {
    /// Tell whether this node is a folder.
    pub const fn is_folder(&self) -> bool {
        self.children.is_some()
    }

    /// Count the files and folders below this node.
    pub fn counts(&self) -> (usize, usize) {
        let Some(children) = &self.children else {
            return (0, 0);
        };
        children.iter().fold((0, 0), |(files, folders), child| {
            let (child_files, child_folders) = child.counts();
            if child.is_folder() {
                (files + child_files, folders + child_folders + 1)
            } else {
                (files + 1, folders)
            }
        })
    }
}

/// Scan `path` into a tree. Links and junctions are listed with their own
/// size and never followed; unreadable entries count as empty.
///
/// # Errors
///
/// The I/O error of reading `path` itself.
pub fn scan(path: &Path) -> io::Result<Node> {
    // The root the user named is followed (a library behind a junction is
    // still the library); links below it are not.
    let mut root = scan_entry(path, &fs::metadata(path)?);
    root.name = path.display().to_string();
    Ok(root)
}

fn scan_entry(path: &Path, metadata: &fs::Metadata) -> Node {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    if !metadata.is_dir() {
        return Node {
            name,
            size: metadata.len(),
            modified,
            children: None,
        };
    }
    let children: Vec<Node> = fs::read_dir(path).map_or_default(|entries| {
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| Some(scan_entry(&entry.path(), &entry.metadata().ok()?)))
            .collect()
    });
    let size = children.iter().map(|child| child.size).sum();
    Node {
        name,
        size,
        modified,
        children: Some(children),
    }
}

/// Order of siblings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum SortKey {
    /// Biggest first.
    #[default]
    Size,
    /// A to Z, case-insensitive.
    Name,
    /// Newest first.
    Date,
}

impl SortKey {
    /// Return the next key, for a key that cycles them.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Size => Self::Name,
            Self::Name => Self::Date,
            Self::Date => Self::Size,
        }
    }

    fn sort(self, nodes: &mut [&Node]) {
        match self {
            Self::Size => nodes.sort_by_key(|node| Reverse(node.size)),
            Self::Name => nodes.sort_by_key(|node| node.name.to_lowercase()),
            Self::Date => nodes.sort_by_key(|node| Reverse(node.modified)),
        }
    }
}

/// What the tree shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeOptions {
    /// Levels below the root shown; `None` for all.
    pub depth: Option<usize>,
    /// Order of siblings.
    pub sort: SortKey,
    /// Hide files.
    pub is_folders_only: bool,
}

/// One line of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow<'a> {
    /// The branch drawing before the name (`│   ├── `).
    pub prefix: String,
    /// The node shown.
    pub node: &'a Node,
}

/// Flatten the tree below `root` into display rows (the root excluded).
pub fn rows(root: &Node, options: TreeOptions) -> Vec<TreeRow<'_>> {
    let mut rows = Vec::new();
    push_rows(root, options, "", 1, &mut rows);
    rows
}

fn push_rows<'a>(
    node: &'a Node,
    options: TreeOptions,
    indent: &str,
    level: usize,
    rows: &mut Vec<TreeRow<'a>>,
) {
    if options.depth.is_some_and(|depth| level > depth) {
        return;
    }
    let Some(children) = &node.children else {
        return;
    };
    let mut shown: Vec<&Node> = children
        .iter()
        .filter(|child| !options.is_folders_only || child.is_folder())
        .collect();
    options.sort.sort(&mut shown);
    let last = shown.len().saturating_sub(1);
    for (index, child) in shown.into_iter().enumerate() {
        let (branch, continuation) = if index == last {
            (LAST_BRANCH, BLANK)
        } else {
            (BRANCH, PIPE)
        };
        rows.push(TreeRow {
            prefix: format!("{indent}{branch}"),
            node: child,
        });
        push_rows(
            child,
            options,
            &format!("{indent}{continuation}"),
            level + 1,
            rows,
        );
    }
}

/// Format a size like `show-films`: `12.32 GB`, or exact bytes.
pub fn format_size(size: u64, is_exact: bool) -> String {
    if is_exact {
        return format!("{size} B");
    }
    #[expect(clippy::cast_precision_loss, reason = "two decimals are shown")]
    let mut value = size as f64;
    let mut unit = 0;
    while value >= BYTES_PER_UNIT && unit < SIZE_UNITS.len() - 1 {
        value /= BYTES_PER_UNIT;
        unit += 1;
    }
    if unit == 0 {
        return format!("{size} B");
    }
    format!("{value:.2} {}", SIZE_UNITS[unit])
}

/// Format a time as local `YYYY-MM-DD HH:MM`.
pub fn format_date(time: SystemTime) -> String {
    jiff::ZonedDateTime::try_from(time).map_or_else(
        |_| "?".to_owned(),
        |zoned| zoned.strftime(DATE_FORMAT).to_string(),
    )
}

/// Name as shown, with a trailing `\` on folders.
pub fn display_name(node: &Node) -> String {
    if node.is_folder() && !node.name.ends_with(FOLDER_SUFFIX) {
        format!("{}{FOLDER_SUFFIX}", node.name)
    } else {
        node.name.clone()
    }
}

/// Render the whole tree as text: one aligned line per entry and a closing
/// `Total:` line.
pub fn render(root: &Node, options: TreeOptions, is_exact: bool) -> String {
    let rows = rows(root, options);
    let size_of = |node: &Node| format_size(node.size, is_exact);
    let width = rows
        .iter()
        .map(|row| size_of(row.node).len())
        .chain(std::iter::once(size_of(root).len()))
        .max()
        .unwrap_or(0);
    let line = |node: &Node, label: String| {
        format!(
            "{:>width$}  {}  {label}",
            size_of(node),
            format_date(node.modified)
        )
    };
    let mut text = line(root, display_name(root));
    text.push('\n');
    for row in &rows {
        text.push_str(&line(
            row.node,
            format!("{}{}", row.prefix, display_name(row.node)),
        ));
        text.push('\n');
    }
    let (files, folders) = root.counts();
    let _ = write!(
        text,
        "\nTotal: {} — {files} file(s), {folders} folder(s)\n",
        size_of(root)
    );
    text
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn file(name: &str, size: u64, age: u64) -> Node {
        Node {
            name: name.to_owned(),
            size,
            modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 - age),
            children: None,
        }
    }

    fn folder(name: &str, children: Vec<Node>) -> Node {
        let size = children.iter().map(|child| child.size).sum();
        Node {
            name: name.to_owned(),
            size,
            modified: SystemTime::UNIX_EPOCH,
            children: Some(children),
        }
    }

    fn sample() -> Node {
        folder(
            "Films",
            vec![
                folder("Small (2001)", vec![file("small.mkv", 10, 5)]),
                folder(
                    "Big (1999)",
                    vec![
                        file("big.mkv", 3_000, 1),
                        folder("Subs", vec![file("a.srt", 2, 9)]),
                    ],
                ),
                file("loose.txt", 1, 0),
            ],
        )
    }

    fn names(root: &Node, options: TreeOptions) -> Vec<String> {
        rows(root, options)
            .iter()
            .map(|row| format!("{}{}", row.prefix, row.node.name))
            .collect()
    }

    const ALL: TreeOptions = TreeOptions {
        depth: None,
        sort: SortKey::Size,
        is_folders_only: false,
    };

    #[test]
    fn sorts_biggest_first_with_branches() {
        assert_eq!(
            names(&sample(), ALL),
            [
                "├── Big (1999)",
                "│   ├── big.mkv",
                "│   └── Subs",
                "│       └── a.srt",
                "├── Small (2001)",
                "│   └── small.mkv",
                "└── loose.txt",
            ]
        );
    }

    #[test]
    fn limits_depth_hides_files_and_sorts_by_name_or_date() {
        let shallow = TreeOptions {
            depth: Some(1),
            sort: SortKey::Name,
            is_folders_only: true,
        };
        assert_eq!(
            names(&sample(), shallow),
            ["├── Big (1999)", "└── Small (2001)"]
        );
        let by_date = TreeOptions {
            depth: Some(1),
            sort: SortKey::Date,
            is_folders_only: false,
        };
        assert_eq!(names(&sample(), by_date)[0], "├── loose.txt");
    }

    #[test]
    fn formats_sizes_like_show_films() {
        assert_eq!(format_size(512, false), "512 B");
        assert_eq!(format_size(1_536, false), "1.50 KB");
        assert_eq!(format_size(13_229_000_000, false), "12.32 GB");
        assert_eq!(format_size(1_536, true), "1536 B");
    }

    #[test]
    fn counts_files_and_folders() {
        assert_eq!(sample().counts(), (4, 3));
    }

    #[test]
    fn renders_aligned_lines_and_a_total() {
        let text = render(
            &sample(),
            TreeOptions {
                depth: Some(1),
                ..ALL
            },
            false,
        );
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with("2.94 KB  "));
        assert!(lines[0].ends_with("  Films\\"));
        assert!(lines[1].ends_with("├── Big (1999)\\"));
        assert!(lines[3].starts_with("    1 B  "));
        assert_eq!(
            lines.last().copied(),
            Some("Total: 2.94 KB — 4 file(s), 3 folder(s)")
        );
    }

    #[test]
    fn scans_a_real_folder_without_following_links() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("Film (2001)")).unwrap();
        fs::write(
            root.path().join("Film (2001)").join("a.mkv"),
            vec![0_u8; 100],
        )
        .unwrap();
        fs::write(root.path().join("b.txt"), b"xyz").unwrap();
        let tree = scan(root.path()).unwrap();
        assert_eq!(tree.size, 103);
        assert_eq!(tree.counts(), (2, 1));
        assert_eq!(tree.name, root.path().display().to_string());
    }

    /// Make a directory junction with `mklink /J` (no privilege needed).
    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) {
        let status = std::process::Command::new("cmd")
            .arg("/c")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(target)
            .output()
            .unwrap()
            .status;
        assert!(status.success());
    }

    #[cfg(windows)]
    #[test]
    fn follows_a_junction_root_but_no_junction_below_it() {
        let base = tempfile::tempdir().unwrap();
        let real = base.path().join("real");
        let outside = base.path().join("outside");
        fs::create_dir_all(real.join("Film (2001)")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(real.join("Film (2001)").join("a.mkv"), vec![0_u8; 100]).unwrap();
        fs::write(outside.join("huge.bin"), vec![0_u8; 5_000]).unwrap();
        junction(&real.join("link"), &outside);
        let root_link = base.path().join("Films");
        junction(&root_link, &real);
        let tree = scan(&root_link).unwrap();
        assert_eq!(tree.size, 100, "the inner junction is not traversed");
        let link = tree
            .children
            .as_deref()
            .unwrap()
            .iter()
            .find(|child| child.name == "link")
            .unwrap();
        assert!(!link.is_folder());
    }

    #[test]
    fn cycles_sort_keys() {
        assert_eq!(SortKey::Size.next().next().next(), SortKey::Size);
    }
}
