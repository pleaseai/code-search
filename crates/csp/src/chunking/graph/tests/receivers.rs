//! Receiver binding extraction tests (#275 step 3).

use super::*;
use crate::graph::Binding;

/// `(name, type, scope symbol name)` of each binding, for readable asserts.
fn named(symbols: &[GraphSymbol], bindings: &[Binding]) -> Vec<(String, String, Option<String>)> {
    bindings
        .iter()
        .map(|b| {
            let scope = b.scope.map(|s| symbols[s as usize].name.clone());
            (b.name.clone(), b.ty.clone(), scope)
        })
        .collect()
}

fn has(
    language: &str,
    got: &[(String, String, Option<String>)],
    name: &str,
    ty: &str,
    scope: Option<&str>,
) {
    assert!(
        got.iter()
            .any(|(n, t, s)| n == name && t == ty && s.as_deref() == scope),
        "{language}: ({name}, {ty}, {scope:?}) not in {got:?}"
    );
}

#[test]
fn offline_python_bindings_for_locals_parameters_and_fields() {
    let src = "\
import models

class Service:
    repo: Repo

    def __init__(self, store: Store):
        self.cache = models.Cache()
        self.log: Logger = make()
        store.open()

    def run(self, opt: Optional[Repo] = None):
        x = Repo(1)
        y = helper()
        unused = Repo(2)
        x.save()
        opt.save()
        self.cache.get()
        self.log.info()
        self.repo.save()
        y.go()
";
    let f = graph_facts(src);
    let got = named(&f.symbols, &f.bindings);
    has("python", &got, "x", "Repo", Some("run"));
    has("python", &got, "store", "Store", Some("__init__"));
    has("python", &got, "opt", "Optional", Some("run"));
    // `self.x = A()` and `self.x: A` are fields of the class.
    has("python", &got, "cache", "Cache", Some("Service"));
    has("python", &got, "log", "Logger", Some("Service"));
    has("python", &got, "repo", "Repo", Some("Service"));
    // A plain callee is recorded as it is written; resolution decides.
    has("python", &got, "y", "helper", Some("run"));
    // A name no call uses as its receiver is not kept.
    assert!(got.iter().all(|(n, _, _)| n != "unused"), "{got:?}");
    assert_eq!(got.len(), 7, "{got:?}");
}

#[test]
fn offline_python_self_field_outside_a_class_is_dropped() {
    let f = graph_facts("def f(self):\n    self.x = A()\n    self.x.g()\n");
    assert!(f.bindings.is_empty(), "{:?}", f.bindings);
}

#[test]
fn offline_python_untyped_parameters_bind_an_unknown_type() {
    let src = "\
def run(self, x, y=1, *rest, **kw):
    f = lambda z: z.go()
    x.save()
    y.save()
    rest.count()
    kw.get()
    self.save()
";
    let f = graph_facts(src);
    let got = named(&f.symbols, &f.bindings);
    has("python", &got, "x", "", Some("run"));
    has("python", &got, "y", "", Some("run"));
    // A lambda has no symbol: its parameters land in the enclosing function.
    has("python", &got, "z", "", Some("run"));
    has("python", &got, "rest", "", Some("run"));
    has("python", &got, "kw", "", Some("run"));
    // `self` and `cls` are receivers, not parameters to shadow.
    assert!(got.iter().all(|(n, _, _)| n != "self"), "{got:?}");
}

#[test]
fn offline_python_untyped_parameter_shadows_a_module_binding() {
    // `x = A()` at module level does not type `run`'s parameter `x`; a typed
    // parameter still narrows.
    let src = "\
class A:
    def save(self): pass
class B:
    def save(self): pass
x = A()
def run(x):
    x.save()
def typed(y: B):
    y.save()
";
    let f = graph_facts(src);
    let file = crate::graph::FileGraph {
        symbols: f.symbols,
        calls: f.calls,
        bindings: f.bindings,
        ..crate::graph::FileGraph::default()
    };
    let graphs = crate::graph::FileGraphs::from([("m.py".to_string(), file)]);
    let graph = crate::graph::resolve(&graphs, &[], false);
    let from = |caller: &str| -> Vec<(u32, f64)> {
        let mut got: Vec<(u32, f64)> = graph
            .edges()
            .iter()
            .filter(|e| {
                e.caller_symbol()
                    .and_then(|id| graph.symbol(id))
                    .is_some_and(|s| s.name == caller)
            })
            .map(|e| (graph.symbol(e.callee).unwrap().line, e.confidence))
            .collect();
        got.sort_by_key(|&(line, _)| line);
        got
    };
    let run = from("run");
    assert_eq!(run.len(), 2, "{run:?}");
    assert!(run.iter().all(|&(_, c)| c < 1.0), "{run:?}");
    assert_eq!(from("typed"), vec![(4, 1.0)]);
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn bindings_for_constructor_locals_parameters_and_fields() {
    type Wanted<'a> = &'a [(&'a str, &'a str, Option<&'a str>)];
    let cases: [(&str, &str, Wanted); 5] = [
        (
            "java",
            "class S {\n  private Repo repo;\n  void f(Store store) {\n    var x = new Repo();\n    Cache<K> c = get();\n    x.save(); store.open(); repo.save(); this.repo.save(); c.get();\n    run(l -> l.go()); run((m, n) -> m.go()); run((var v) -> v.go());\n  }\n}\n",
            &[
                ("x", "Repo", Some("f")),
                ("store", "Store", Some("f")),
                ("repo", "Repo", Some("S")),
                ("c", "Cache", Some("f")),
                // Untyped lambda parameters: an unknown type.
                ("l", "", Some("f")),
                ("m", "", Some("f")),
                // `var` declares no type: `var x` also binds an unknown type
                // next to its constructor's, and `(var v) ->` shadows.
                ("x", "", Some("f")),
                ("v", "", Some("f")),
            ],
        ),
        (
            "csharp",
            "class S {\n  private Repo repo;\n  Log Logger { get; set; }\n  void F(Store store) {\n    var x = new Repo();\n    Cache c = Get();\n    x.Save(); store.Open(); repo.Save(); this.Logger.Info(); c.Get();\n    Run(l => l.Go()); Run((m, n) => m.Go()); Run((var v) => v.Go());\n  }\n}\n",
            &[
                ("x", "Repo", Some("F")),
                ("store", "Store", Some("F")),
                ("repo", "Repo", Some("S")),
                ("Logger", "Log", Some("S")),
                ("c", "Cache", Some("F")),
                ("l", "", Some("F")),
                ("m", "", Some("F")),
                ("v", "", Some("F")),
            ],
        ),
        (
            "cpp",
            "class S {\n  Repo* repo;\n  void f(const Store& store, Pool* pool) {\n    Repo a;\n    Repo b(1);\n    Repo* c = new Repo();\n    auto d = Repo(2);\n    auto e = new Repo();\n    Repo* g;\n    a.save(); b.save(); c->save(); d.save(); e->save(); store.open(); pool->get(); repo->save(); g->save();\n  }\n};\n",
            // A C++ function symbol spans its whole definition, so the body's
            // locals and the parameters belong to the function; the field stays
            // the class's.
            &[
                ("a", "Repo", Some("f")),
                ("b", "Repo", Some("f")),
                ("c", "Repo", Some("f")),
                ("d", "Repo", Some("f")),
                ("e", "Repo", Some("f")),
                ("g", "Repo", Some("f")),
                ("store", "Store", Some("f")),
                ("pool", "Pool", Some("f")),
                ("repo", "Repo", Some("S")),
            ],
        ),
        (
            "typescript",
            "class S {\n  repo: Repo;\n  cache = new Cache();\n  constructor(private store: Store) {}\n  run(opt: Repo, n?: Num, u, v?) {\n    const x = new Repo();\n    let y: Promise<Repo> = get();\n    x.save(); opt.save(); n.go(); this.repo.save(); this.cache.get(); this.store.open(); y.then();\n    u.go(); v.go(); run(w => w.go());\n  }\n  all(...items) { items.go(); }\n}\n",
            &[
                ("x", "Repo", Some("run")),
                ("opt", "Repo", Some("run")),
                ("n", "Num", Some("run")),
                ("repo", "Repo", Some("S")),
                ("cache", "Cache", Some("S")),
                ("store", "Store", Some("S")),
                ("y", "Promise", Some("run")),
                ("u", "", Some("run")),
                ("v", "", Some("run")),
                ("w", "", Some("run")),
                ("items", "", Some("all")),
            ],
        ),
        (
            "rust",
            "struct S { repo: Repo }\nimpl S {\n  fn f(&self, store: &mut Store, r: &'a a::Repo<T>) {\n    let x = Repo::new();\n    let y: Cache = make();\n    let z = Repo { id: 1 };\n    let m = Repo::make_b();\n    let d = Repo::default();\n    let g = |c| c.go();\n    x.save(); store.open(); r.save(); y.get(); z.save(); self.repo.save(); m.save(); d.save();\n  }\n}\n",
            &[
                ("x", "Repo", Some("f")),
                ("store", "Store", Some("f")),
                ("r", "Repo", Some("f")),
                ("y", "Cache", Some("f")),
                ("z", "Repo", Some("f")),
                ("repo", "Repo", Some("S")),
                ("d", "Repo", Some("f")),
                ("c", "", Some("f")),
            ],
        ),
    ];
    for (language, src, wanted) in cases {
        let ast = crate::chunking::core::try_chunk_with_definitions(src, language, 750)
            .unwrap_or_else(|e| panic!("{language}: {e:?}"));
        let graph = ast.graph.unwrap_or_else(|| panic!("{language}: no graph"));
        let got = named(&graph.symbols, &graph.bindings);
        for (name, ty, scope) in wanted {
            has(language, &got, name, ty, *scope);
        }
        // A local's scope lies on the caller chain of the call it is the
        // receiver of, so the resolver's scope walk reaches it.
        for b in graph.bindings.iter().filter(|b| b.scope.is_some()) {
            let receiver = graph
                .calls
                .iter()
                .find(|c| c.qualifier.as_deref() == Some(b.name.as_str()));
            if let Some(call) = receiver {
                let mut chain = call.caller;
                while chain.is_some() && chain != b.scope {
                    chain = graph.symbols[chain.unwrap() as usize].parent;
                }
                assert_eq!(chain, b.scope, "{language}: {b:?} vs {call:?}");
            }
        }
        // Only a constructor-like associated function binds its type: Rust's
        // `let m = Repo::make_b()` binds nothing.
        if language == "rust" {
            assert!(got.iter().all(|(n, _, _)| n != "m"), "{got:?}");
        }
        // `var`, `auto` and the like never become a type.
        assert!(
            got.iter()
                .all(|(_, t, _)| !["var", "auto", "let"].contains(&t.as_str())),
            "{language}: {got:?}"
        );
    }
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn self_this_and_bound_receivers_resolve_to_their_type_end_to_end() {
    // AC-012: `A` (its `save` on line 2) and `B` both define `save`; `A`'s
    // `run` calls it on `self`/`this` and on a local of type `A`.
    let cases: [(&str, &str); 6] = [
        (
            "java",
            "class A {\n  void save() {}\n  void run() { this.save(); A x = new A(); x.save(); }\n}\nclass B { void save() {} }\n",
        ),
        (
            "csharp",
            "class A {\n  void Save() {}\n  void Run() { this.Save(); var x = new A(); x.Save(); }\n}\nclass B { void Save() {} }\n",
        ),
        (
            "cpp",
            "class A {\n  void save() {}\n  void run() { this->save(); A x; x.save(); }\n};\nclass B { void save() {} };\n",
        ),
        (
            "typescript",
            "class A {\n  save() {}\n  run() { this.save(); const x = new A(); x.save(); }\n}\nclass B { save() {} }\n",
        ),
        (
            "python",
            "class A:\n    def save(self): pass\n    def run(self):\n        self.save(); x = A(); x.save()\nclass B:\n    def save(self): pass\n",
        ),
        (
            "rust",
            "struct A;\nimpl A { fn save(&self) {} fn run(&self) { self.save(); let x = A::new(); x.save(); } }\nimpl B { fn save(&self) {} }\n",
        ),
    ];
    for (language, src) in cases {
        let ast = crate::chunking::core::try_chunk_with_definitions(src, language, 750)
            .unwrap_or_else(|e| panic!("{language}: {e:?}"));
        let file = ast.graph.unwrap_or_else(|| panic!("{language}: no graph"));
        let graphs = crate::graph::FileGraphs::from([("a".to_string(), file)]);
        let graph = crate::graph::resolve(&graphs, &[], false);
        let saves: Vec<(u32, f64)> = graph
            .edges()
            .iter()
            .filter_map(|e| {
                let callee = graph.symbol(e.callee)?;
                callee
                    .name
                    .eq_ignore_ascii_case("save")
                    .then_some((callee.line, e.confidence))
            })
            .collect();
        assert!(!saves.is_empty(), "{language}: no edge to save");
        assert!(
            saves
                .iter()
                .all(|&(line, confidence)| line == 2 && confidence == 1.0),
            "{language}: {saves:?}"
        );
    }
}

/// Start-edges of `src` as (callee line, caller name, confidence), plus the
/// symbol names, resolved from a one-file graph of `language`.
type StartFacts = (Vec<(u32, String, f64)>, Vec<String>, Vec<String>);

fn start_edges(language: &str, src: &str) -> StartFacts {
    let ast = crate::chunking::core::try_chunk_with_definitions(src, language, 750).unwrap();
    let file = ast.graph.unwrap();
    let bindings: Vec<String> = file.bindings.iter().map(|b| b.name.clone()).collect();
    let names: Vec<String> = file.symbols.iter().map(|s| s.name.clone()).collect();
    let graphs = crate::graph::FileGraphs::from([("a".to_string(), file)]);
    let graph = crate::graph::resolve(&graphs, &[], false);
    let edges = graph
        .edges()
        .iter()
        .filter_map(|e| {
            let callee = graph.symbol(e.callee)?;
            let caller = graph.symbol(e.caller_symbol()?)?;
            (callee.name == "Start").then_some((callee.line, caller.name.clone(), e.confidence))
        })
        .collect();
    (edges, names, bindings)
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn cpp_constructor_style_locals_bind_their_type() {
    // AC-001/AC-010: `Log` (line 1) and `Other` both define `Start`.
    let head = "class Log { public: void Start() {} };\nclass Other { public: void Start() {} };\n";
    let bodies = [
        // AC-001
        "void run() {\n  Log sink(Mode::kStrict);\n  sink.Start();\n}\n",
        // AC-002
        "void run() {\n  ns::Log sink(ns::Mode::kStrict);\n  sink.Start();\n}\n",
        // A nested block, a lambda body, a `for` body and a `case` label.
        "void run() {\n  if (x) {\n    Log sink(Mode::kStrict);\n    sink.Start();\n  }\n}\n",
        "void run() {\n  auto f = [&] {\n    Log sink(Mode::kStrict);\n    sink.Start();\n  };\n}\n",
        "void run() {\n  for (;;) {\n    Log sink(Mode::kStrict);\n    sink.Start();\n  }\n}\n",
        "void run(int k) {\n  switch (k) {\n    case 1:\n      Log sink(Mode::kStrict);\n      sink.Start();\n  }\n}\n",
    ];
    for body in bodies {
        let src = format!("{head}{body}");
        let (edges, names, bindings) = start_edges("cpp", &src);
        assert!(
            bindings.contains(&"sink".to_string()),
            "{body}: {bindings:?}"
        );
        // AC-003: `sink` is no symbol.
        assert!(!names.contains(&"sink".to_string()), "{body}: {names:?}");
        assert_eq!(edges.len(), 1, "{body}: {edges:?}");
        // `Log::Start` only (line 1), called from `run` or its lambda's `run`.
        assert_eq!((edges[0].0, edges[0].2), (1, 1.0), "{body}: {edges:?}");
        assert_eq!(edges[0].1, "run", "{body}: {edges:?}");
    }
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn cpp_local_object_keeps_its_chunk_definition() {
    let src = "void run() {\n  Log sink(Mode::kStrict);\n}\n";
    let ast = crate::chunking::core::try_chunk_with_definitions(src, "cpp", 750).unwrap();
    let defs: Vec<(String, u32)> = ast
        .definitions
        .unwrap()
        .iter()
        .flatten()
        .map(|d| (d.name.clone(), d.line))
        .collect();
    assert!(defs.contains(&("sink".to_string(), 2)), "{defs:?}");
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn cpp_scope_level_prototypes_stay_symbols_without_bindings() {
    // AC-004/AC-011. The calls use both names as receivers, so the receiver
    // filter would keep a binding wrongly made from either prototype.
    let src = "int helper(Config c);\nnamespace n {\nint other(Config c);\nvoid run() {\n  helper.save();\n  other.save();\n}\n}\n";
    let (_, names, bindings) = start_edges("cpp", src);
    assert!(names.contains(&"helper".to_string()), "{names:?}");
    assert!(names.contains(&"other".to_string()), "{names:?}");
    assert!(bindings.is_empty(), "{bindings:?}");
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn c_local_prototype_keeps_its_symbol() {
    let src = "void run(void) {\n  int helper(int c);\n  helper(1);\n}\n";
    let (_, names, _) = start_edges("c", src);
    assert!(names.contains(&"helper".to_string()), "{names:?}");
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn cpp_this_calls_in_out_of_line_methods_narrow_to_their_type() {
    // AC-003: `A::g` (line 1) and `B::g` (line 2) both exist; `A::f` calls `this->g()`.
    // AC-004: `Repo::save` (line 3) and `Cache::save` both exist; `A::f` calls
    // `this->repo.save()` on its `Repo repo` field.
    let src = "class A { Repo repo; void g() {} void f(); };\nclass B { void g() {} };\nclass Repo { public: void save() {} };\nclass Cache { public: void save() {} };\nvoid A::f() {\n  this->g();\n  this->repo.save();\n}\n";
    let ast = crate::chunking::core::try_chunk_with_definitions(src, "cpp", 750).unwrap();
    let file = ast.graph.unwrap();
    let graphs = crate::graph::FileGraphs::from([("a".to_string(), file)]);
    let graph = crate::graph::resolve(&graphs, &[], false);
    let edges = |name: &str| -> Vec<(u32, u32, f64)> {
        graph
            .edges()
            .iter()
            .filter_map(|e| {
                let callee = graph.symbol(e.callee)?;
                let caller = graph.symbol(e.caller_symbol()?)?;
                (callee.name == name && caller.name == "f").then_some((
                    callee.line,
                    callee.start_line,
                    e.confidence,
                ))
            })
            .collect()
    };
    let g = edges("g");
    assert_eq!(g.len(), 1, "{g:?}");
    // `A::g`, never `B::g`.
    assert_eq!((g[0].0, g[0].2), (1, 1.0), "{g:?}");
    let save = edges("save");
    assert_eq!(save.len(), 1, "{save:?}");
    assert_eq!((save[0].0, save[0].2), (3, 1.0), "{save:?}");
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn kotlin_receivers_narrow_to_their_declared_type() {
    // `Repo.save` is on line 2 and `Cache.save` on line 6; `caller` is the
    // function whose calls are read. Kotlin bodies are multi-line: the grammar
    // mis-parses a one-line body.
    let types =
        "class Repo {\n    fun save() {\n    }\n}\nclass Cache {\n    fun save() {\n    }\n}\n";
    // (name, class body, expected `save` callee lines, confidence 1.0?)
    let cases: [(&str, &str, &[u32], bool); 10] = [
        (
            "AC-006 declared type",
            "class S {\n    fun f() {\n        val repo: Repo = makeRepo()\n        repo.save()\n    }\n}\n",
            &[2],
            true,
        ),
        (
            "AC-007 constructor",
            "class S {\n    fun f() {\n        val r = Repo()\n        r.save()\n    }\n}\n",
            &[2],
            true,
        ),
        (
            "AC-008 constructor property",
            "class S(val repo: Repo) {\n    fun f() {\n        repo.save()\n        this.repo.save()\n    }\n}\n",
            &[2],
            true,
        ),
        (
            "class-body property",
            "class S {\n    val repo: Repo = makeRepo()\n    fun f() {\n        repo.save()\n    }\n}\n",
            &[2],
            true,
        ),
        (
            "parameter",
            "class S {\n    fun f(c: Cache) {\n        c.save()\n    }\n}\n",
            &[6],
            true,
        ),
        (
            "vararg parameter is an array of its declared type",
            "class S {\n    fun f(vararg repos: Repo) {\n        repos.save()\n    }\n}\n",
            &[2, 6],
            false,
        ),
        (
            "vararg constructor property is an array of its declared type",
            "class S(vararg val repos: Repo) {\n    fun f() {\n        repos.save()\n    }\n}\n",
            &[2, 6],
            false,
        ),
        (
            "AC-010 factory without a declared type",
            "class S {\n    fun f() {\n        val r = makeRepo()\n        r.save()\n    }\n}\n",
            &[2, 6],
            false,
        ),
        (
            "lambda parameter has no type",
            "class S(val repo: Repo) {\n    fun f() {\n        list.forEach { repo ->\n            repo.save()\n        }\n    }\n}\n",
            &[2, 6],
            false,
        ),
        (
            "secondary constructor parameter is no field",
            "class S {\n    constructor(repo: Repo) {\n    }\n    fun f() {\n        repo.save()\n    }\n}\n",
            &[2, 6],
            false,
        ),
    ];
    for (case, body, want, exact) in cases {
        let src = format!("{types}{body}");
        let ast = crate::chunking::core::try_chunk_with_definitions(&src, "kotlin", 750)
            .unwrap_or_else(|e| panic!("{case}: {e:?}"));
        let file = ast.graph.unwrap_or_else(|| panic!("{case}: no graph"));
        let graphs = crate::graph::FileGraphs::from([("S.kt".to_string(), file)]);
        let graph = crate::graph::resolve(&graphs, &[], false);
        let mut got: Vec<(u32, f64)> = graph
            .edges()
            .iter()
            .filter_map(|e| {
                let callee = graph.symbol(e.callee)?;
                (callee.name == "save").then_some((callee.line, e.confidence))
            })
            .collect();
        got.sort_by_key(|&(line, _)| line);
        let lines: Vec<u32> = got.iter().map(|&(l, _)| l).collect();
        assert_eq!(lines, want, "{case}: {got:?}");
        assert_eq!(got.iter().all(|&(_, c)| c == 1.0), exact, "{case}: {got:?}");
    }
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn a_kotlin_this_call_narrows_to_its_class() {
    // AC-009: `A.g` (line 2) and `B.g` both exist; `A.f` calls `this.g()`.
    let src = "class A {\n    fun g() {\n    }\n    fun f() {\n        this.g()\n    }\n}\nclass B {\n    fun g() {\n    }\n}\n";
    let ast = crate::chunking::core::try_chunk_with_definitions(src, "kotlin", 750).unwrap();
    let graphs = crate::graph::FileGraphs::from([("A.kt".to_string(), ast.graph.unwrap())]);
    let graph = crate::graph::resolve(&graphs, &[], false);
    let got: Vec<(u32, f64)> = graph
        .edges()
        .iter()
        .filter_map(|e| {
            let callee = graph.symbol(e.callee)?;
            (callee.name == "g").then_some((callee.line, e.confidence))
        })
        .collect();
    assert_eq!(got, vec![(2, 1.0)]);
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn a_kotlin_this_field_in_a_named_companion_resolves_against_the_companion() {
    // `Service.repo` is a `Cache`, `Named.repo` a `Repo`: `this.repo.save()` in
    // the companion's `f` reads the companion's field, so only `Repo.save` links.
    let src = "class Repo {\n    fun save() {\n    }\n}\nclass Cache {\n    fun save() {\n    }\n}\nclass Service {\n    val repo: Cache = Cache()\n    companion object Named {\n        val repo: Repo = Repo()\n        fun f() {\n            this.repo.save()\n        }\n    }\n}\n";
    let ast = crate::chunking::core::try_chunk_with_definitions(src, "kotlin", 750).unwrap();
    let graphs = crate::graph::FileGraphs::from([("S.kt".to_string(), ast.graph.unwrap())]);
    let graph = crate::graph::resolve(&graphs, &[], false);
    let got: Vec<(u32, f64)> = graph
        .edges()
        .iter()
        .filter_map(|e| {
            let callee = graph.symbol(e.callee)?;
            (callee.name == "save").then_some((callee.line, e.confidence))
        })
        .collect();
    assert_eq!(got, vec![(2, 1.0)]);
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn a_kotlin_this_call_in_a_named_companion_links_the_companions_own_function() {
    // `this.g()` in the companion's `f` calls the companion's `g`, not the unrelated top-level `Named.g`.
    let src = "class Service {\n    companion object Named {\n        fun g() {\n        }\n        fun f() {\n            this.g()\n        }\n    }\n}\nclass Named {\n    fun g() {\n    }\n}\n";
    let ast = crate::chunking::core::try_chunk_with_definitions(src, "kotlin", 750).unwrap();
    let graphs = crate::graph::FileGraphs::from([("S.kt".to_string(), ast.graph.unwrap())]);
    let graph = crate::graph::resolve(&graphs, &[], false);
    let got: Vec<(u32, f64)> = graph
        .edges()
        .iter()
        .filter_map(|e| {
            let callee = graph.symbol(e.callee)?;
            (callee.name == "g").then_some((callee.line, e.confidence))
        })
        .collect();
    assert_eq!(got, vec![(3, 1.0)]);
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn a_kotlin_class_nested_in_a_named_companion_keeps_its_own_this_fields() {
    // `Nested.repo` is a `Cache`, the companion's a `Repo`: `this.repo.save()` in `Nested.f` reads `Nested`'s field.
    let src = "class Repo {\n    fun save() {\n    }\n}\nclass Cache {\n    fun save() {\n    }\n}\nclass Service {\n    companion object Named {\n        val repo: Repo = Repo()\n        class Nested {\n            val repo: Cache = Cache()\n            fun f() {\n                this.repo.save()\n            }\n        }\n    }\n}\n";
    let ast = crate::chunking::core::try_chunk_with_definitions(src, "kotlin", 750).unwrap();
    let graphs = crate::graph::FileGraphs::from([("S.kt".to_string(), ast.graph.unwrap())]);
    let graph = crate::graph::resolve(&graphs, &[], false);
    let got: Vec<(u32, f64)> = graph
        .edges()
        .iter()
        .filter_map(|e| {
            let callee = graph.symbol(e.callee)?;
            (callee.name == "save").then_some((callee.line, e.confidence))
        })
        .collect();
    assert_eq!(got, vec![(6, 1.0)]);
}

#[test]
#[ignore = "downloads tree-sitter grammars from GitHub releases"]
fn an_untyped_lambda_parameter_shadows_a_typed_field() {
    // `repo -> repo.save()` in `S.f`: the lambda's `repo` is not the field
    // `Repo repo`, so the call is not narrowed to `Repo.save`.
    let src = "class Repo { void save() {} }\nclass Cache { void save() {} }\nclass S {\n  Repo repo;\n  void f() { run(repo -> repo.save()); }\n}\n";
    let ast = crate::chunking::core::try_chunk_with_definitions(src, "java", 750).unwrap();
    let file = ast.graph.expect("graph");
    let graphs = crate::graph::FileGraphs::from([("S.java".to_string(), file)]);
    let graph = crate::graph::resolve(&graphs, &[], false);
    let saves: Vec<u32> = graph
        .edges()
        .iter()
        .filter_map(|e| graph.symbol(e.callee))
        .filter(|s| s.name == "save")
        .map(|s| s.line)
        .collect();
    assert_eq!(saves.len(), 2, "{saves:?}");
}
