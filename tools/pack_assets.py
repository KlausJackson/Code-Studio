"""Packs the grammars, themes and icon fonts of VS Code (MIT) into assets/builtin.zip.
Usage: python tools/pack_assets.py "<VS Code>/resources/app"
"""
import json, re, sys, zipfile, os
app = sys.argv[1]
ext = os.path.join(app, "extensions")
keep = """bat clojure coffeescript configuration-editing cpp csharp css dart diff docker dotenv fsharp git-base go groovy
handlebars hlsl html ini java javascript json julia latex less log lua make markdown-basics objective-c perl php powershell
pug python r razor restructuredtext ruby rust scss shaderlab shellscript sql swift theme-abyss theme-defaults
theme-kimbie-dark theme-monokai theme-monokai-dimmed theme-quietlight theme-red theme-seti theme-solarized-dark
theme-solarized-light theme-tomorrow-night-blue typescript-basics vb xml yaml""".split()
out = zipfile.ZipFile("assets/builtin.zip", "w", zipfile.ZIP_DEFLATED, compresslevel=9)
def minify(text):
    try: return json.dumps(json.loads(text), ensure_ascii=False, separators=(",", ":"))
    except Exception: return text   # JSON with comments: the app reads those too
for name in keep:
    d = os.path.join(ext, name)
    if not os.path.isdir(d): print("missing", name); continue
    p = json.load(open(os.path.join(d, "package.json"), encoding="utf-8"))
    nls = os.path.join(d, "package.nls.json")
    nls = json.load(open(nls, encoding="utf-8")) if os.path.exists(nls) else {}
    def tr(v):
        if isinstance(v, str) and re.fullmatch(r"%.+%", v): v = nls.get(v[1:-1], v)
        return v if not isinstance(v, dict) else v.get("message", v) if "message" in v else {k: tr(x) for k, x in v.items()}
    def walk(v):
        return [walk(x) for x in v] if isinstance(v, list) else {k: walk(x) for k, x in v.items()} if isinstance(v, dict) else tr(v)
    c = p.get("contributes", {})
    c = {k: walk(c[k]) for k in ("languages", "grammars", "themes", "iconThemes", "snippets") if k in c}
    slim = {"name": p["name"], "publisher": "vscode", "displayName": tr(p.get("displayName", name)), "version": p.get("version"), "contributes": c}
    out.writestr(f"{name}/package.json", json.dumps(slim, ensure_ascii=False))
    for root, _, files in os.walk(d):
        for f in files:
            rel = os.path.relpath(os.path.join(root, f), d).replace("\\", "/")
            if rel.startswith("package") or not (rel.endswith((".json", ".tmLanguage", ".tmTheme", ".woff", ".code-snippets", ".svg"))): continue
            if "/" in rel and not rel.split("/")[0] in ("syntaxes", "themes", "icons", "snippets", "fileicons"): continue
            if rel == "cgmanifest.json" or rel.startswith("tsconfig"): continue
            data = open(os.path.join(root, f), "rb").read()
            if f.endswith((".json", ".code-snippets")): data = minify(data.decode("utf-8")).encode()
            out.writestr(f"{name}/{rel}", data)
out.write(os.path.join(app, "node_modules/@vscode/codicons/dist/codicon.ttf"), "codicon.ttf")
out.close()
print(os.path.getsize("assets/builtin.zip"), "bytes")
