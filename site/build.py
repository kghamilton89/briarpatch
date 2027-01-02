"""Render the existing guides as static HTML. Run from the repository root."""

from hashlib import sha256
from html import escape
from pathlib import Path
import json
import posixpath
import re
import shutil
from string import Template
from tempfile import TemporaryDirectory
from urllib.parse import urlsplit

from markdown_it import MarkdownIt

REPO = "https://github.com/kghamilton89/briarpatch"
GUIDES = {
    "Get started": {
        "README.md": "Run your first check",
        "docs/ci.md": "Add GitHub Actions",
        "docs/compatibility.md": "Compatibility and upgrades",
    },
    "Common tasks": {
        "docs/agents.md": "Use an editor or agent",
        "docs/ci.md#baselines": "Set a baseline",
        "docs/ci.md#reviewed-exceptions": "Allow an exception",
        "docs/reference.md#duplication": "Find duplicate code",
        "docs/reference.md#review-functions-and-private-methods": "Review unused code",
        "docs/ci.md#json-report": "Read a JSON report",
    },
    "Reference": {
        "docs/reference.md": "Commands and rules",
        "docs/cognitive-complexity.md": "Understand a score",
        "docs/symbols.md": "Trace calls and files",
        "docs/laravel.md": "Check Laravel apps",
    },
    "Install": {
        "docs/composer.md": "Composer",
        "docs/homebrew.md": "Homebrew",
        "docs/verify.md": "Verify a download",
    },
}
ROUTES = {
    path: "docs" if path == "README.md" else path.removesuffix(".md")
    for group in GUIDES.values()
    for path in group
    if "#" not in path
}
MD = MarkdownIt("commonmark", {"html": False}).enable("table")


def read(path):
    return Path(path).read_text(encoding="utf-8")


def guide(source):
    text = read(source)
    if source == "README.md":
        # Keep the same quickstart and installation options as the README.
        start = text.index("## Try the first check")
        end = text.index("## Learn more")
        text = "# Run your first check\n\n" + text[start:end]
    return MD.parse(text)


def headings(tokens):
    anchors = {}
    for i, token in enumerate(tokens):
        if token.type != "heading_open":
            continue
        label = tokens[i + 1].content
        slug = re.sub(r"[^a-z0-9 -]", "", label.lower()).replace(" ", "-")
        if not slug or slug in anchors:
            raise ValueError(f"Ambiguous heading {label}")
        token.attrSet("id", slug)
        anchors[slug] = label
    return anchors


def guide_url(source, path, fragment, anchors):
    if fragment and fragment not in anchors[path]:
        raise ValueError(f"Missing heading {fragment} in {path} linked from {source}")
    dest = posixpath.relpath(ROUTES[path], ROUTES[source]) + "/"
    return dest + (f"#{fragment}" if fragment else "")


def link(source, href, anchors):
    url = urlsplit(href)
    if url.scheme or url.netloc:
        return href
    path = (
        posixpath.normpath(posixpath.join(posixpath.dirname(source), url.path))
        if url.path
        else source
    )
    if path not in ROUTES:
        if not Path(path).exists() or path.startswith(("../", "/")):
            raise ValueError(f"Broken link in {source} to {href}")
        kind = "tree" if Path(path).is_dir() else "blob"
        return f"{REPO}/{kind}/main/{path}" + (f"#{url.fragment}" if url.fragment else "")
    return guide_url(source, path, url.fragment, anchors)


def sidebar(source, anchors):
    for group, pages in GUIDES.items():
        yield f"<h2>{escape(group)}</h2>"
        for target, label in pages.items():
            current = ' aria-current="page"' if target == source else ""
            path, _, fragment = target.partition("#")
            href = guide_url(source, path, fragment, anchors)
            yield f'<a href="{href}"{current}>{escape(label)}</a>'


def asset(name):
    # Keep cached scripts and styles in sync with the markup across deployments.
    digest = sha256((Path("site/static") / name).read_bytes()).hexdigest()
    return f"static/{name}?v={digest[:16]}"


def write_guides(output):
    template = Template(read("site/guide.html"))
    pages = {source: guide(source) for source in ROUTES}
    anchors = {source: headings(tokens) for source, tokens in pages.items()}
    for source, tokens in pages.items():
        for token in tokens:
            # Markdown tables express column alignment as inline styles, blocked by CSP.
            if token.type in {"th_open", "td_open"} and "style" in token.attrs:
                alignment = token.attrs.pop("style").removeprefix("text-align:")
                token.attrSet("class", f"align-{alignment}")
            for child in token.children or []:
                if child.type == "link_open":
                    child.attrSet("href", link(source, child.attrGet("href"), anchors))
        title, *sections = anchors[source].items()
        html = template.substitute(
            title=escape(title[1]),
            style=asset("style.css"),
            script=asset("site.js"),
            root="../" * len(ROUTES[source].split("/")),
            source=f"{REPO}/blob/main/{source}",
            sidebar="\n".join(sidebar(source, anchors)),
            contents="\n".join(f'<a href="#{key}">{escape(label)}</a>' for key, label in sections),
            article=MD.renderer.render(tokens, MD.options, {}),
        )
        folder = output / ROUTES[source]
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "index.html").write_text(html, encoding="utf-8")


def installers(output):
    version, = re.findall(r"Run `briarpatch --version` to confirm `([0-9a-z.-]+)`", read("README.md"))
    checksums = {}
    for line in read("site/SHA256SUMS").splitlines():
        digest, name = line.split("  ")
        if name in checksums or not re.fullmatch("[a-f0-9]{64}", digest):
            raise ValueError("Invalid installer checksum")
        checksums[name] = digest
    for script, platforms in [
        ("install.sh", {"MAC": "aarch64-apple-darwin.tar.gz", "LINUX": "x86_64-unknown-linux-gnu.tar.gz"}),
        ("install.ps1", {"WINDOWS": "x86_64-pc-windows-msvc.zip"}),
    ]:
        text = read(f"site/{script}.in").replace("@VERSION@", version)
        for key, suffix in platforms.items():
            text = text.replace(f"@{key}@", checksums[f"briarpatch-{version}-{suffix}"])
        (output / script).write_text(text, encoding="utf-8", newline="\n")


def build(output):
    shutil.copytree("site/static", output / "static")
    installers(output)
    shutil.copyfile("site/llms.txt", output / "llms.txt")
    for name in ("briarpatch-dark.svg", "mark.svg"):
        shutil.copyfile(Path("assets") / name, output / "static" / name)
    write_guides(output)
    demo = output / "demo"
    demo.mkdir()
    (demo / "index.html").write_text(Template(read("site/demo.html")).substitute(
        repo=REPO, style=asset("style.css"), demo_style=asset("demo.css"),
        sources=escape(json.dumps({path.name: read(str(path))
                                   for path in sorted(Path("examples/demo").glob("*.php"))})),
        script=asset("demo.js"), report=escape(read("site/static/demo.json")),
    ), encoding="utf-8")
    home = Template(read("site/index.html")).substitute(
        repo=REPO,
        style=asset("style.css"),
        script=asset("site.js"),
        scene=asset("scene.js"),
        track=asset("night-trail.mp3"),
    )
    (output / "index.html").write_text(home, encoding="utf-8")


if __name__ == "__main__":
    target = Path("target/site")
    target.parent.mkdir(exist_ok=True)
    with TemporaryDirectory(dir=target.parent) as temp:
        output = Path(temp) / "public"
        build(output)
        if target.exists():
            shutil.rmtree(target)
        output.rename(target)
    print(f"Built the homepage and {len(ROUTES)} guides in {target}")
