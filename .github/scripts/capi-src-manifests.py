"""Write the manifests and lock file of the C library's source archive
(libdsd2pcm-<version>-src.tar.gz, made by make-capi-src.sh).

    python3 -I .github/scripts/capi-src-manifests.py SRC OUT

SRC holds the repository's Cargo.toml, crates/dsd2pcm/Cargo.toml and
crates/dsd2pcm-capi/Cargo.toml (a checkout, or the files git archive took from the release
commit). OUT receives the archive's Cargo.toml, Cargo.lock and the two crates' Cargo.toml.
Prints the version.

The archive must build with `cargo build --offline --locked` and an empty CARGO_HOME. Its
dependencies (VENDORED below) come from a vendor/ folder that make-capi-src.sh adds, with
the lock file; Cargo resolves optional and dev-dependencies too, even when nothing turns
them on, and fails offline without a registry index, so the manifests lose them. So:

- the workspace has the two crates only, with the same [workspace.package], the dsd2pcm
  entry of [workspace.dependencies] (default features off), the entries of the VENDORED
  crates (dsd2pcm inherits them with `workspace = true`) and the same [profile] tables;
- dsd2pcm keeps the dependencies named in VENDORED (rusty_flac among them, for the feature
  `flac-encode`: FLAC output, on by default in the C library) and loses its dev-dependencies (the
  archive has no tests), the optional claxon and the feature `flac` that turns it on (FLAC input: the C
  library is built without it), and declares cfg(feature = "flac") as known, so the sources compile without a warning;
- dsd2pcm-capi loses its `flac` feature, which only forwards dsd2pcm's.

Every other key is kept as it is. Anything this script does not know (a new dependency, a
new top-level table, a feature that needs `flac`) stops it, so a change to the manifests is
looked at before it reaches the archive. The written files are read back and must parse to
exactly the transformed tables. The lock file is not written here. Standard library only (Python 3.11 or later).
"""

import copy
import json
import sys
import tomllib
from pathlib import Path

CRATES = ("dsd2pcm", "dsd2pcm-capi")
# Keys a crate manifest may have; anything else stops the script.
CRATE_KEYS = {"package", "lib", "features", "dependencies", "dev-dependencies", "lints"}
# Registry crates the archive carries in vendor/ (a new one is looked at before it ships).
VENDORED = {"prodash", "rusty_flac", "tempfile", "thiserror"}
# Features of dsd2pcm that may turn on a vendored crate.
VENDORED_FEATURES = {"flac-encode": ["dep:rusty_flac"]}
# Features that are not in the archive (the C library is built without them).
STRIPPED = ("flac",)
FLAC_CFG = {"level": "warn", "check-cfg": ['cfg(feature, values("flac"))']}


class Refused(Exception):
    pass


def need(cond, msg):
    if not cond:
        raise Refused(msg)


def workspace(root):
    need(set(root) <= {"workspace", "profile"}, f"Cargo.toml: unknown tables {sorted(set(root) - {'workspace', 'profile'})}")
    ws = root["workspace"]
    need(set(ws) <= {"resolver", "members", "package", "dependencies", "lints"}, f"[workspace]: unknown keys {sorted(set(ws) - {'resolver', 'members', 'package', 'dependencies', 'lints'})}")
    for c in CRATES:
        need(f"crates/{c}" in ws.get("members", []), f"[workspace] members: no crates/{c}")
    dep = ws.get("dependencies", {}).get("dsd2pcm")
    need(isinstance(dep, dict) and dep.get("path") == "crates/dsd2pcm", "[workspace.dependencies] dsd2pcm: not the path crates/dsd2pcm")
    need(dep.get("default-features") is False, "[workspace.dependencies] dsd2pcm: default features must be off")
    need(set(dep) <= {"path", "version", "default-features"}, f"[workspace.dependencies] dsd2pcm: unknown keys {sorted(dep)}")
    out = {"workspace": {"resolver": ws["resolver"], "members": [f"crates/{c}" for c in CRATES]}}
    if "package" in ws:
        out["workspace"]["package"] = copy.deepcopy(ws["package"])
    out["workspace"]["dependencies"] = {"dsd2pcm": copy.deepcopy(dep)}
    # The registry crates dsd2pcm inherits (`x.workspace = true`) keep their entries, which
    # must come from the registry. An entry nothing in VENDORED names is left out.
    for d, spec in ws.get("dependencies", {}).items():
        if d in VENDORED:
            need(isinstance(spec, str) or (isinstance(spec, dict) and not {"path", "git", "registry"} & set(spec)), f"[workspace.dependencies] {d}: not from the crates.io registry")
            out["workspace"]["dependencies"][d] = copy.deepcopy(spec)
    # The crates inherit the lints (`[lints] workspace = true`); dsd2pcm's unexpected_cfgs
    # entry is added here, as a crate cannot both inherit and add lints.
    lints = copy.deepcopy(ws.get("lints", {}))
    need(set(lints) <= {"rust", "clippy"}, f"[workspace.lints]: unknown tables {sorted(lints)}")
    need("unexpected_cfgs" not in lints.get("rust", {}), "[workspace.lints.rust]: unexpected_cfgs is set by this script")
    lints.setdefault("rust", {})["unexpected_cfgs"] = copy.deepcopy(FLAC_CFG)
    out["workspace"]["lints"] = lints
    if "profile" in root:
        out["profile"] = copy.deepcopy(root["profile"])
    return out


def strip_flac(name, m):
    """The manifest without the `flac` feature; features that need it stop the script."""
    feats = m.get("features", {})
    for f, v in feats.items():
        if f in STRIPPED or f == "default":
            continue
        need(not any(x in STRIPPED or x.split("/")[-1] in STRIPPED or x == "dep:claxon" for x in v), f"{name}: feature {f} needs flac")
    for f in STRIPPED:
        feats.pop(f, None)
    if "default" in feats:
        feats["default"] = [x for x in feats["default"] if x not in STRIPPED]


def crate(name, m, ws_deps=()):
    need(set(m) <= CRATE_KEYS, f"{name}: unknown tables {sorted(set(m) - CRATE_KEYS)}")
    m = copy.deepcopy(m)
    m.pop("dev-dependencies", None)
    strip_flac(name, m)
    deps = m.get("dependencies", {})
    if name == "dsd2pcm":
        spec = deps.pop("claxon", None)
        need(spec is None or (isinstance(spec, dict) and spec.get("optional") is True), "dsd2pcm: claxon is not optional")
        need(set(deps) <= VENDORED, f"dsd2pcm: dependencies the archive cannot build offline: {sorted(set(deps) - VENDORED)}")
        for d, spec in deps.items():
            need(isinstance(spec, str) or (isinstance(spec, dict) and not {"path", "git", "registry"} & set(spec)), f"dsd2pcm: dependency {d} is not from the crates.io registry")
            need(not (isinstance(spec, dict) and spec.get("workspace") is True) or d in ws_deps, f"dsd2pcm: dependency {d} is not in [workspace.dependencies] of the archive")
        if not deps:
            m.pop("dependencies", None)
        need(m.get("lints") in (None, {"workspace": True}), "dsd2pcm: lints other than `workspace = true`")
        m["lints"] = {"workspace": True}
    else:
        need(m.get("lints") in (None, {"workspace": True}), f"{name}: lints other than `workspace = true`")
        need(deps == {"dsd2pcm": {"workspace": True}}, f"{name}: dependencies other than the workspace's dsd2pcm: {sorted(deps)}")
    for f, v in m.get("features", {}).items():
        known = name == "dsd2pcm" and v == VENDORED_FEATURES.get(f)
        need(known or all(not x.startswith("dep:") for x in v), f"{name}: feature {f} turns on a dependency")
    return m


# A minimal TOML writer for what Cargo manifests hold here: strings, booleans, integers,
# arrays of those, and tables. A table under the top level (or under workspace, profile and
# lints) gets a [header]; deeper tables are written inline.
SECTION_PARENTS = {(), ("workspace",), ("workspace", "lints"), ("profile",), ("lints",)}


def value(v):
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, int):
        return str(v)
    if isinstance(v, str):
        return json.dumps(v)  # ASCII, with \" \\ \uXXXX escapes: a valid TOML basic string
    if isinstance(v, list):
        return "[" + ", ".join(value(x) for x in v) + "]"
    if isinstance(v, dict):
        return "{ " + ", ".join(f"{key(k)} = {value(x)}" for k, x in v.items()) + " }" if v else "{}"
    raise Refused(f"cannot write {type(v).__name__} {v!r}")


def key(k):
    return k if k and all(c.isalnum() or c in "-_" for c in k) else json.dumps(k)


def write_table(path, t, lines):
    subs = []
    body = []
    for k, v in t.items():
        if isinstance(v, dict) and path in SECTION_PARENTS:
            subs.append((k, v))
        else:
            body.append(f"{key(k)} = {value(v)}")
    if path and (body or not subs):
        lines.append("")
        lines.append("[" + ".".join(key(p) for p in path) + "]")
    lines.extend(body)
    for k, v in subs:
        write_table(path + (k,), v, lines)


def dump(doc, header):
    lines = [f"# {h}" if h else "#" for h in header]
    write_table((), doc, lines)
    return "\n".join(lines) + "\n"


def main(argv):
    if len(argv) != 3:
        print(__doc__.strip(), file=sys.stderr)
        return 2
    src, out = Path(argv[1]), Path(argv[2])
    root = tomllib.loads((src / "Cargo.toml").read_text())
    version = root["workspace"]["package"]["version"]
    header = [
        f"Generated for the C library's source archive (libdsd2pcm-{version}-src.tar.gz) by",
        ".github/scripts/capi-src-manifests.py from the repository's manifest: see README.md.",
    ]
    docs = {Path("Cargo.toml"): workspace(root)}
    for c in CRATES:
        m = tomllib.loads((src / "crates" / c / "Cargo.toml").read_text())
        need(m["package"]["name"] == c, f"crates/{c}/Cargo.toml: package {m['package']['name']}")
        docs[Path("crates") / c / "Cargo.toml"] = crate(c, m, docs[Path("Cargo.toml")]["workspace"]["dependencies"])
    for rel, doc in docs.items():
        text = dump(doc, header)
        need(tomllib.loads(text) == doc, f"{rel}: the written file does not read back as written")
        (out / rel).parent.mkdir(parents=True, exist_ok=True)
        (out / rel).write_text(text)
    print(version)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv))
    except Refused as e:
        print(f"capi-src-manifests.py: {e}", file=sys.stderr)
        sys.exit(1)
