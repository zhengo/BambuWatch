"""从已审查的公开 Markdown 生成只读摘要。默认只检查，不访问网络。"""

import argparse
import json
import re
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "docs/PROJECTDESK.json"
SOURCES = {
    "features": "docs/FEATURES.md",
    "bugs": "docs/BUGS.md",
    "decisions": "docs/DECISIONS.md",
    "releases": "CHANGELOG.md",
}
PLATFORMS = {"Windows", "macOS", "iPhone", "Android", "HarmonyOS"}
STATES = {"已登记", "已批准", "实现中", "待验收", "已验收", "暂缓", "不做"}
VERSION = r"[0-9]+\.[0-9]+\.[0-9]+"
RELEASE = re.compile(
    r"正式发布 · (\d{4}-\d{2}-\d{2}) · (\w+) · \[([^\]]+)\]"
    r"\(https://github\.com/zhengo/BambuWatch/releases/tag/((?:[a-z]+/)?v("
    + VERSION + r')) "GitHub Release ([1-9][0-9]{0,18})"\)'
)


def require(valid, message):
    if not valid:
        raise ValueError(message)


def cells(line):
    require(line.startswith("|") and line.endswith("|"), "表格行不完整")
    return [value.strip() for value in line[1:-1].split("|")]


def records(kind, text):
    header = ["编号", "标题", "状态", "平台"]
    if kind != "decisions":
        header.extend(["各端验收", "实际版本", "更新日期"])
    if kind == "features":
        header.append("验收记录")
    start = text.index("\n|") + 1
    first, rule, *body = text[start:].split("\n\n", 1)[0].splitlines()
    require(cells(first) == header and cells(rule) == ["---"] * len(header), "公开表头不匹配")
    for line in body:
        fields = cells(line)
        require(len(fields) == len(header), "列数不匹配")
        key, title, state, names = fields[:4]
        platforms = names.split("、")
        require(re.fullmatch(r"[A-Z][A-Z0-9-]*[0-9]", key), "编号无效")
        require(len(set(platforms)) == len(platforms) and set(platforms) <= PLATFORMS, "平台无效")
        require(state in ({"已决定"} if kind == "decisions" else STATES), "状态无效")
        row = dict(id=key, title=title, status=state, platforms=platforms)
        if kind != "decisions":
            checks, version, updated = fields[4:7]
            pairs = [entry.split("=") for entry in checks.split("、")]
            require(len(pairs) == len(platforms) and all(len(p) == 2 for p in pairs), "验收项缺失")
            row["checks"] = dict(pairs)
            require(set(row["checks"]) == set(platforms), "验收平台不匹配")
            values = set(row["checks"].values())
            require(values <= {"已验", "待验", "不适用", "未知"}, "验收值无效")
            if state == "已验收":
                require("已验" in values and values <= {"已验", "不适用"}, "仍有待验项")
            if version != "—":
                require(re.fullmatch(VERSION, version), "版本无效")
                row["actual"] = version
            if updated != "—":
                row["updated"] = date.fromisoformat(updated).isoformat()
            if kind == "features" and (state == "已验收" or fields[7] != "—"):
                proof = "CHANGELOG.md#" + version.replace(".", "")
                require("actual" in row and fields[7] == f"[交付记录](../{proof})", "请核对验收记录")
                row["proof"] = proof
        yield row


def releases(text):
    section = ""
    for line in text.splitlines():
        if line.startswith("## "):
            section = line[3:]
        if line.startswith("正式发布"):
            match = RELEASE.fullmatch(line)
            require(match, "发布行格式错误")
            published, platform, title, tag, version, release_id = match.groups()
            require(version == section and platform in PLATFORMS, "标签与版本或平台不匹配")
            yield dict(id=tag, title=title, status="已发布", platforms=[platform],
                       actual=version, updated=date.fromisoformat(published).isoformat(),
                       proof="Release-" + release_id)


def generate():
    sources = {}
    for kind, path in SOURCES.items():
        text = (ROOT / path).read_text(encoding="utf-8")
        rows = list(releases(text) if kind == "releases" else records(kind, text))
        require(rows and len({row["id"] for row in rows}) == len(rows), f"{path} 为空或有重复编号")
        if kind == "releases":
            require(len({row["proof"] for row in rows}) == len(rows), "发布证据编号重复")
        for row in rows:
            require(re.fullmatch(r"[一-鿿A-Za-z0-9 ，、]{1,60}", row["title"]), "请核实公开短标题")
        sources[kind] = {"path": path, "rows": rows}
    log = (ROOT / SOURCES["releases"]).read_text(encoding="utf-8")
    for item in sources["bugs"]["rows"]:
        if item["status"] == "已验收":
            require("actual" in item, "已验收的问题缺少修复版本")
            section = log.partition(f"\n## {item['actual']}\n")[2].split("\n## ", 1)[0]
            link = f"| [{item['id']}](docs/BUGS.md#{item['id'].lower()}) |"
            require(link in section, "版本记录中缺少已验收问题的交付记录")
            item["proof"] = "CHANGELOG.md#" + item["actual"].replace(".", "")
    for item in sources["features"]["rows"]:
        if "proof" in item:
            section = log.partition(f"\n## {item['actual']}\n")[2].split("\n## ", 1)[0]
            require(f"| [{item['id']}](docs/FEATURES.md#" in section, "版本记录中缺少对应交付编号")
    return json.dumps({"schemaVersion": 1, "sources": sources}, ensure_ascii=False, indent=2) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--write", action="store_true", help="刷新本地 JSON")
    mode.add_argument("--check", action="store_true", help="检查内容一致性（默认）")
    args = parser.parse_args()
    try:
        content = generate().encode("utf-8")
        if args.write:
            OUTPUT.write_bytes(content)
        elif not OUTPUT.exists() or OUTPUT.read_bytes() != content:
            parser.error("只读摘要未同步，请核对源表后用 --write 刷新")
    except (ValueError, OSError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
