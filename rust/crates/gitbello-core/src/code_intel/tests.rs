use super::*;
use crate::highlight::Language;

/// `text`'s outline, a line each: `line kind Scope.name first-last` (a
/// local's end is the last line it is seen on; `;` marks a declaration).
fn dump(id: &str, text: &str) -> Vec<String> {
    let language = Language::by_id(id).expect("language");
    let syntax = tokens::syntax_of(language, text.as_bytes());
    outline(&syntax, text.as_bytes())
        .iter()
        .map(|d| {
            let scope = d.scope.as_ref().map_or(String::new(), |s| format!("{s}."));
            let end = if d.kind.is_local() {
                d.until
            } else {
                d.last_line
            };
            format!(
                "{} {} {scope}{} {}-{end}{}",
                d.line,
                d.kind.id(),
                d.name,
                d.first_line,
                if d.declaration { ";" } else { "" }
            )
        })
        .collect()
}

/// A language, a file and its outline.
type Case = (&'static str, &'static str, &'static [&'static str]);

const CASES: &[Case] = &[
    (
        "rust",
        r#"/// Opens it.
#[inline]
pub fn open<T>(path: &Path, (a, b): (T, T)) -> T
where
    T: Copy,
{
    let mut count = 0;
    let text = "fn fake() {";
    for item in path {
        run(|x| x + 1);
    }
    a
}

pub struct Repo {
    pub root: PathBuf,
}

impl Repo {
    const MAX: usize = 3;
    pub fn root(&self) -> &Path {
        &self.root
    }
}

enum Kind {
    One,
    Two(u8),
}

trait Git {
    fn run(&self);
}

mod inner;
type Rows = Vec<u8>;
macro_rules! row {
    () => {};
}
"#,
        &[
            "3 function open 1-13",
            "3 parameter open.path 3-13",
            "3 parameter open.a 3-13",
            "3 parameter open.b 3-13",
            "7 local open.count 7-13",
            "8 local open.text 8-13",
            "9 local open.item 9-11",
            "10 parameter open.x 10-10",
            "15 type Repo 15-17",
            "16 variable Repo.root 16-16",
            "20 constant Repo.MAX 20-20",
            "21 function Repo.root 21-23",
            "26 type Kind 26-29",
            "27 constant Kind.One 27-27",
            "28 constant Kind.Two 28-28",
            "31 type Git 31-33",
            "32 function Git.run 32-32;",
            "35 module inner 35-35;",
            "36 type Rows 36-36",
            "37 macro row 37-39",
        ],
    ),
    (
        "zig",
        r#"const std = @import("std");
pub const Point = struct {
    x: i32,
    pub fn add(self: Point, other: Point) Point {
        var sum = self.x + other.x;
        return .{ .x = sum };
    }
};
"#,
        &[
            "1 constant std 1-1",
            "2 type Point 2-8",
            "3 variable Point.x 3-3",
            "4 function Point.add 4-7",
            "4 parameter add.other 4-7",
            "5 local add.sum 5-7",
        ],
    ),
    (
        "gdscript",
        r#"class_name DiffView
extends Control

signal picked(row: int)
enum Mode { ONE, ALL }
const MAX := 3
@export var width: int = 4

## Draws a row.
func _draw_row(row: int, at := Vector2.ZERO) -> void:
	var text := "x"
	for i: int in row:
		var inner := i
	print(text)


class Inner:
	var size := 1

	static func make() -> Inner:
		return null
"#,
        &[
            "1 type DiffView 1-21",
            "4 function DiffView.picked 4-4",
            "5 type DiffView.Mode 5-5",
            "5 constant Mode.ONE 5-5",
            "5 constant Mode.ALL 5-5",
            "6 constant DiffView.MAX 6-6",
            "7 variable DiffView.width 7-7",
            "10 function DiffView._draw_row 9-14",
            "10 parameter _draw_row.row 10-14",
            "10 parameter _draw_row.at 10-14",
            "11 local _draw_row.text 11-14",
            "12 local _draw_row.i 12-14",
            "13 local _draw_row.inner 13-14",
            "17 type DiffView.Inner 17-21",
            "18 variable Inner.size 18-18",
            "20 function Inner.make 20-21",
        ],
    ),
    (
        "python",
        r#"LIMIT = 3

@dataclass
class Repo(Base):
    """def fake(): pass"""
    root: str = "."

    @property
    async def name(self, *args, sep=",", **rest) -> str:
        value = sep
        with open(self.root) as handle:
            pass
        return value

def main(): return LIMIT
"#,
        &[
            "1 constant LIMIT 1-1",
            "4 type Repo 3-13",
            "6 variable Repo.root 6-6",
            "9 function Repo.name 8-13",
            "9 parameter name.args 9-13",
            "9 parameter name.sep 9-13",
            "9 parameter name.rest 9-13",
            "10 local name.value 10-13",
            "11 local name.handle 11-13",
            "15 function main 15-15",
        ],
    ),
    (
        "ruby",
        r#"module Git
  LIMIT = 3

  # Opens it.
  class Repo < Base
    attr_reader :root

    def self.open(path, mode: 1)
      repo = new(path)
      repo
    end

    def empty?
      true
    end
  end
end
"#,
        &[
            "1 module Git 1-17",
            "2 constant Git.LIMIT 2-2",
            "5 type Git.Repo 4-16",
            "6 variable Repo.root 6-6",
            "8 function Repo.open 8-11",
            "8 parameter open.path 8-11",
            "8 parameter open.mode 8-11",
            "9 local open.repo 9-11",
            "13 function Repo.empty 13-15",
        ],
    ),
    (
        "javascript",
        r#"export const LIMIT = 3;
const pick = (row, { side }) => {
  let at = row;
  return at;
};

/** Draws. */
export default class View extends Base {
  #rows = [];
  static async draw(row, ...rest) {
    if (row) {
      call(row);
    }
  }
}

function* walk(from = 0) {}
"#,
        &[
            "1 constant LIMIT 1-1",
            "2 function pick 2-5",
            "2 parameter pick.row 2-5",
            "2 parameter pick.side 2-5",
            "3 local pick.at 3-5",
            "8 type View 7-15",
            "9 variable View.rows 9-9",
            "10 function View.draw 10-14",
            "10 parameter draw.row 10-14",
            "10 parameter draw.rest 10-14",
            "17 function walk 17-17",
            "17 parameter walk.from 17-17",
        ],
    ),
    (
        "typescript",
        r#"export interface Row {
  text: string;
  pick(at: number): void;
}
type Rows = Row[];
enum Side { Left, Right }
abstract class View<T> {
  private rows: Rows = [];
  constructor(readonly side: Side) {}
  get first(): Row {
    const { text, pick: other } = this.rows[0];
    return this.rows[0];
  }
}
namespace Git {
  export function open(path?: string) {}
}
"#,
        &[
            "1 type Row 1-4",
            "2 variable Row.text 2-2",
            "3 function Row.pick 3-3;",
            "5 type Rows 5-5",
            "6 type Side 6-6",
            "6 constant Side.Left 6-6",
            "6 constant Side.Right 6-6",
            "7 type View 7-14",
            "8 variable View.rows 8-8",
            "9 function View.constructor 9-9",
            "9 variable View.side 9-9",
            "9 parameter constructor.side 9-9",
            "10 function View.first 10-13",
            "11 local first.text 11-13",
            "11 local first.other 11-13",
            "15 module Git 15-17",
            "16 function Git.open 16-16",
            "16 parameter open.path 16-16",
        ],
    ),
    (
        "c",
        r#"#define LIMIT 3
#define ROW(a, b) \
  ((a) + (b))
typedef struct node {
  int value;
  struct node *next;
} node_t;
static const char *names[] = {"a", "b"};
int open(const char *path, int mode);

/* Opens it. */
int open(const char *path, int mode)
{
#if WIN
  int fd = 1;
#else
  int fd = 2;
#endif
  for (int i = 0; i < mode; i++) {
    call(i);
  }
  return fd;
}
"#,
        &[
            "1 macro LIMIT 1-1",
            "2 macro ROW 2-3",
            "4 type node 4-7",
            "5 variable node.value 5-5",
            "6 variable node.next 6-6",
            "7 type node_t 4-7",
            "8 variable names 8-8",
            "9 function open 9-9;",
            "12 function open 11-23",
            "12 parameter open.path 12-23",
            "12 parameter open.mode 12-23",
            "15 local open.fd 15-23",
            "17 local open.fd 17-23",
            "19 local open.i 19-21",
        ],
    ),
    (
        "cpp",
        r#"namespace git {
template <typename T>
class Repo : public Base {
 public:
  explicit Repo(std::string root) : root_(root) {}
  ~Repo();
  T *open(int row) const;
 private:
  std::string root_;
};

template <typename T>
T *Repo<T>::open(int row) const {
  auto it = row;
  return nullptr;
}
enum class Side { Left, Right = 4 };
using Rows = std::vector<int>;
}
"#,
        &[
            "1 module git 1-19",
            "3 type git.Repo 2-10",
            "5 function Repo.Repo 5-5",
            "5 parameter Repo.root 5-5",
            "7 function Repo.open 7-7;",
            "9 variable Repo.root_ 9-9",
            "13 function Repo.open 12-16",
            "13 parameter open.row 12-16",
            "14 local open.it 14-16",
            "17 type git.Side 17-17",
            "17 constant Side.Left 17-17",
            "17 constant Side.Right 17-17",
            "18 type git.Rows 18-18",
        ],
    ),
    (
        "glsl",
        r#"layout(location = 0) in vec3 position;
uniform mat4 view;
struct Light { vec3 color; };
vec3 shade(vec3 normal, inout float k) {
  float d = k;
  return normal * d;
}
"#,
        &[
            "1 variable position 1-1",
            "2 variable view 2-2",
            "3 type Light 3-3",
            "3 variable Light.color 3-3",
            "4 function shade 4-7",
            "4 parameter shade.normal 4-7",
            "4 parameter shade.k 4-7",
            "5 local shade.d 5-7",
        ],
    ),
    (
        "godot_shader",
        r#"shader_type canvas_item;
uniform float amount : hint_range(0.0, 1.0) = 0.5;
const int STEPS = 3;
void fragment() {
	vec4 tint = COLOR;
	COLOR = tint * amount;
}
"#,
        &[
            "2 variable amount 2-2",
            "3 constant STEPS 3-3",
            "4 function fragment 4-7",
            "5 local fragment.tint 5-7",
        ],
    ),
    (
        "csharp",
        r#"namespace Git;

public record Point(int X, int Y);

/// <summary>A repo.</summary>
[Serializable]
public sealed class Repo<T> : Base where T : new()
{
    private readonly List<int> _rows = new();
    public string Name { get; set; }
    public int Count => _rows.Count;

    public async Task<int> Open(string path, int mode = 1)
    {
        var text = path;
        foreach (var row in _rows) { Call(row); }
        return 1;
    }
}

interface IGit { void Run(); }
enum Side { Left, Right }
"#,
        &[
            "1 module Git 1-1",
            "3 type Git.Point 3-3",
            "3 variable Point.X 3-3",
            "3 variable Point.Y 3-3",
            "7 type Git.Repo 5-19",
            "9 variable Repo._rows 9-9",
            "10 variable Repo.Name 10-10",
            "11 variable Repo.Count 11-11",
            "13 function Repo.Open 13-18",
            "13 parameter Open.path 13-18",
            "13 parameter Open.mode 13-18",
            "15 local Open.text 15-18",
            "16 local Open.row 16-16",
            "21 type Git.IGit 21-21",
            "21 function IGit.Run 21-21;",
            "22 type Git.Side 22-22",
            "22 constant Side.Left 22-22",
            "22 constant Side.Right 22-22",
        ],
    ),
    (
        "java",
        r#"package git;

@Entity
public class Repo extends Base {
    static final int MAX = 3;
    private Map<String, Integer> rows = new HashMap<>();

    public Repo(String root) { this.root = root; }

    @Override
    public <T> List<T> open(final String path, int... modes) throws IOException {
        int count = 0;
        for (String part : path.split(",")) { call(part); }
        return null;
    }

    enum Side { LEFT, RIGHT; }
}
"#,
        &[
            "4 type Repo 3-18",
            "5 constant Repo.MAX 5-5",
            "6 variable Repo.rows 6-6",
            "8 function Repo.Repo 8-8",
            "8 parameter Repo.root 8-8",
            "11 function Repo.open 10-15",
            "11 parameter open.path 11-15",
            "11 parameter open.modes 11-15",
            "12 local open.count 12-15",
            "13 local open.part 13-13",
            "17 type Repo.Side 17-17",
            "17 constant Side.LEFT 17-17",
            "17 constant Side.RIGHT 17-17",
        ],
    ),
    (
        "dart",
        r#"typedef Pick = void Function(int row);
const limit = 3;
class View extends StatelessWidget {
  final String title;
  View({required this.title});
  @override
  Widget build(BuildContext context) {
    final rows = <int>[];
    return Text(title);
  }
  int get count => 1;
}
int add(int a, int b) => a + b;
"#,
        &[
            "1 type Pick 1-1",
            "2 constant limit 2-2",
            "3 type View 3-12",
            "4 variable View.title 4-4",
            "5 function View.View 5-5;",
            "7 function View.build 6-10",
            "7 parameter build.context 7-10",
            "8 local build.rows 8-10",
            "11 variable View.count 11-11",
            "13 function add 13-13",
            "13 parameter add.a 13-13",
            "13 parameter add.b 13-13",
        ],
    ),
    (
        "kotlin",
        r#"typealias Rows = List<Int>
data class Repo(val root: String) {
    var count = 0
    fun <T> open(path: String, mode: Int = 1): T {
        val text = path
        return text
    }
    companion object { const val MAX = 3 }
}
fun String.shout() = uppercase()
"#,
        &[
            "1 type Rows 1-1",
            "2 type Repo 2-9",
            "2 variable Repo.root 2-2",
            "3 variable Repo.count 3-3",
            "4 function Repo.open 4-7",
            "4 parameter open.path 4-7",
            "4 parameter open.mode 4-7",
            "5 local open.text 5-7",
            "8 constant Repo.MAX 8-8",
            "10 function String.shout 10-10",
        ],
    ),
    (
        "swift",
        r#"struct Repo: Git {
    let root: String
    var count: Int { 1 }
    func open(_ path: String, with mode: Int) -> Int {
        guard let file = path else { return 0 }
        return file
    }
}
extension Repo {
    func close() {}
}
enum Side { case left, right(Int) }
"#,
        &[
            "1 type Repo 1-8",
            "2 variable Repo.root 2-2",
            "3 variable Repo.count 3-3",
            "4 function Repo.open 4-7",
            "4 parameter open.path 4-7",
            "4 parameter open.mode 4-7",
            "5 local open.file 5-7",
            "10 function Repo.close 10-10",
            "12 type Side 12-12",
            "12 constant Side.left 12-12",
            "12 constant Side.right 12-12",
        ],
    ),
    (
        "go",
        r#"package git

const (
	Max = 3
	Min
)

var rows, cols = 1, 2

// Repo is one.
type Repo struct {
	Root string
}

func (r *Repo) Open(path string, a, b int) (n int, err error) {
	text := path
	for i, row := range rows {
		call(i, row)
	}
	return
}
"#,
        &[
            "4 constant Max 4-4",
            "5 constant Min 5-5",
            "8 variable rows 8-8",
            "8 variable cols 8-8",
            "11 type Repo 10-13",
            "12 variable Repo.Root 12-12",
            "15 function Repo.Open 15-21",
            "15 parameter Open.path 15-21",
            "15 parameter Open.a 15-21",
            "15 parameter Open.b 15-21",
            "15 parameter Open.r 15-21",
            "15 parameter Open.n 15-21",
            "15 parameter Open.err 15-21",
            "16 local Open.text 16-21",
            "17 local Open.i 17-21",
            "17 local Open.row 17-21",
        ],
    ),
    (
        "php",
        r#"<?php
namespace Git;
const LIMIT = 3;
final class Repo extends Base
{
    private ?string $root = null;
    public function __construct(private int $mode) {}
    public static function open(string $path, &...$rest): self
    {
        $text = $path;
        foreach ($rest as $key => $row) { call($row); }
        return $text;
    }
}
"#,
        &[
            "2 module Git 2-2",
            "3 constant Git.LIMIT 3-3",
            "4 type Git.Repo 4-14",
            "6 variable Repo.root 6-6",
            "7 function Repo.__construct 7-7",
            "7 variable Repo.mode 7-7",
            "7 parameter __construct.mode 7-7",
            "8 function Repo.open 8-13",
            "8 parameter open.path 8-13",
            "8 parameter open.rest 8-13",
            "10 local open.text 10-13",
            "11 local open.key 11-13",
            "11 local open.row 11-13",
        ],
    ),
    (
        "powershell",
        r#"$Limit = 3
function Get-Repo {
    param([string]$Path, [int]$Mode = 1)
    $text = $Path
    foreach ($row in $text) { Write-Host $row }
}
class Repo {
    [string]$Root
    [void] Open([string]$Path) { }
}
enum Side { Left; Right }
"#,
        &[
            "1 variable Limit 1-1",
            "2 function Get-Repo 2-6",
            "3 parameter Get-Repo.Path 3-6",
            "3 parameter Get-Repo.Mode 3-6",
            "4 local Get-Repo.text 4-6",
            "5 local Get-Repo.row 5-6",
            "7 type Repo 7-10",
            "8 variable Repo.Root 8-8",
            "9 function Repo.Open 9-9",
            "9 parameter Open.Path 9-9",
            "11 type Side 11-11",
            "11 constant Side.Left 11-11",
            "11 constant Side.Right 11-11",
        ],
    ),
    (
        "shell",
        r#"#!/bin/sh
LIMIT=3
# Opens it.
open_repo() {
  local path="$1" mode
  text=$path
  for row in $text; do echo "$row"; done
}
function close_repo { :; }
"#,
        &[
            "2 variable LIMIT 2-2",
            "4 function open_repo 3-8",
            "5 local open_repo.path 5-8",
            "5 local open_repo.mode 5-8",
            "6 local open_repo.text 6-8",
            "7 local open_repo.row 7-8",
            "9 function close_repo 9-9",
        ],
    ),
];

#[test]
fn every_language_outlines_its_definitions() {
    let mut wrong = String::new();
    for (id, text, expected) in CASES {
        let got = dump(id, text);
        if got != *expected {
            wrong += &format!("=== {id}\n");
            for line in expected.iter().filter(|e| !got.iter().any(|g| g == *e)) {
                wrong += &format!("- {line}\n");
            }
            for line in got.iter().filter(|g| !expected.contains(&g.as_str())) {
                wrong += &format!("+ {line}\n");
            }
            if got.len() == expected.len() {
                wrong += "(same count: check the order)\n";
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
    let untested: Vec<&str> = Language::all()
        .filter(|l| supports(*l))
        .map(|l| l.id())
        .filter(|id| !CASES.iter().any(|(case, ..)| case == id))
        .collect();
    assert!(untested.is_empty(), "no case for {untested:?}");
}

#[test]
fn a_local_wins_only_inside_its_block() {
    let (id, text, _) = CASES[0];
    let syntax = tokens::syntax_of(Language::by_id(id).expect("rust"), text.as_bytes());
    let all = outline(&syntax, text.as_bytes());
    let at = |name: &str, line: u32| local_at(&all, name, line).map(|d| d.line);
    assert_eq!(at("count", 12), Some(7));
    assert_eq!(at("count", 21), None, "another function");
    assert_eq!(at("item", 10), Some(9));
    assert_eq!(at("item", 12), None, "past the loop");
    assert_eq!(at("open", 5), None, "not a local");
}

/// Text cut anywhere (an edit in progress) never panics or loops.
#[test]
fn unfinished_code_is_read() {
    for (id, text, _) in CASES {
        for (at, _) in text.char_indices().step_by(7) {
            dump(id, &text[..at]);
            dump(id, &text[at..]);
        }
    }
}
