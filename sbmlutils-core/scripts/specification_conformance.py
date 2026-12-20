"""Check Level 3 rules against the XML fixtures from libSBML's validator suite.

Pass the path to src/sbml from the libSBML source tree. No libSBML bindings,
network requests, or files outside the fixture tree are needed.
"""

import argparse
import posixpath
import re
import xml.etree.ElementTree as ET
from collections import Counter
from pathlib import Path

import sbmlutils_core

CASE = re.compile(r"(\d+)-(pass|fail)-\d+-\d+")
LEVEL = re.compile(r"""\blevel\s*=\s*["']3["']|/level3/version[12]/core""")
SOURCE = re.compile(r"""\bcomp:source\s*=\s*["']([^"']+)["']""")
# Multi rule 21407 requires a list even for the two final species features in
# this positive reference case. Keep reporting the difference on every run.
MULTI_DIFFERENCE = ("multi", "7021407-pass-00-01.xml")


def check_multi_lists(xml: str) -> None:
    """Test both omissions separately and together, preserving the original fixture."""
    ns = "{http://www.sbml.org/sbml/level3/version1/multi/version1}"
    root = ET.fromstring(xml)
    lists = ns + "listOfSpeciesFeatureValues"
    missing = [n for n in root.iter(ns + "speciesFeature") if n.find(lists) is None]
    if len(missing) != 2:
        raise RuntimeError("Recheck Multi 21407 against the updated fixture")
    values = {
        n.attrib[ns + "id"]: next(n.iter(ns + "possibleSpeciesFeatureValue")).attrib[
            ns + "id"
        ]
        for n in root.iter(ns + "speciesFeatureType")
    }
    for feature in missing:
        value = values[feature.attrib[ns + "speciesFeatureType"]]
        ET.SubElement(
            ET.SubElement(feature, lists),
            ns + "speciesFeatureValue",
            {ns + "value": value},
        )
    for omitted in [None, *missing]:
        if omitted is not None:
            child = next(omitted.iterfind(lists))
            omitted.remove(child)
        report = sbmlutils_core.validate(
            ET.tostring(root, encoding="unicode"), options={"specification": True}
        )
        violations = [f for f in report["findings"] if f["code"] == 7021407]
        if report["truncated"] or len(violations) != int(omitted is not None):
            raise RuntimeError(
                "Unexpected Multi 21407 result after repairing feature values"
            )
        if omitted is not None:
            omitted.append(child)
    print("Multi 21407 controls passed with both lists and each individual omission")


def sources(xml: str, documents: dict[str, str]) -> dict[str, str]:
    """Resolve relative names only within the preloaded fixture directory."""
    pending = [("", xml)]
    found = {}
    while pending:
        parent, text = pending.pop()
        for source in SOURCE.findall(text):
            key = posixpath.normpath(posixpath.join(parent, source))
            if key not in found and key in documents:
                found[key] = documents[key]
                pending.append((posixpath.dirname(key), documents[key]))
    return found


def main() -> None:
    """Count expected and observed primary rule outcomes by fixture family."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument(
        "--check",
        action="store_true",
        help="Require the libSBML 5.22.0 case count and expected outcomes.",
    )
    args = parser.parse_args()
    roots = [args.root / "validator/test/test-data"]
    roots.extend(sorted(args.root.glob("packages/*/validator/test/test-data")))
    counts: Counter[str] = Counter()
    mismatches: Counter[str] = Counter()
    rules = set()
    unexpected = False
    for root in roots:
        package = root.parents[2].name if root != roots[0] else None
        files = {
            path.relative_to(root).as_posix(): path.read_text(
                encoding="utf-8", errors="replace"
            )
            for path in sorted(root.rglob("*.xml"))
            if path.resolve().is_relative_to(args.root.resolve())
        }
        for path, text in files.items():
            name = Path(path).name
            match = CASE.match(name)
            if not match or not LEVEL.search(text):
                continue
            group = package or Path(path).parent.name.removeprefix(
                "sbml-"
            ).removesuffix("-constraints")
            counts[group] += 1
            code = int(match[1])
            rules.add(code)
            supplied = {}
            if package == "comp" and SOURCE.search(text):
                prefix = posixpath.dirname(path) + "/"
                supplied = sources(
                    text,
                    {
                        k.removeprefix(prefix): v
                        for k, v in files.items()
                        if k.startswith(prefix)
                    },
                )
            report = sbmlutils_core.validate(
                text, sources=supplied, options={"specification": True}
            )
            if report["truncated"] or report["profile"] != "sbml-specification/1":
                raise RuntimeError(f"Incomplete run for {path}")
            occurrences = sum(f["code"] == code for f in report["findings"])
            if args.check and (group, name) == MULTI_DIFFERENCE:
                if occurrences != 2:
                    raise RuntimeError("Expected both missing feature value lists")
                check_multi_lists(text)
            present = occurrences > 0
            if present != (match[2] == "fail"):
                print(
                    group, name, f"rule {code} {'reported' if present else 'missing'}"
                )
                mismatches[group] += 1
                unexpected |= (group, name) != MULTI_DIFFERENCE
    for group, total in sorted(counts.items()):
        print(f"{group:24} {total - mismatches[group]:4}/{total}")
    total = counts.total()
    print(
        f"{total - mismatches.total()}/{total} primary rule outcomes agree across {len(rules)} rule numbers"
    )
    if not total or (
        args.check
        and (
            total != 4358 or len(rules) != 951 or unexpected or mismatches.total() != 1
        )
    ):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
