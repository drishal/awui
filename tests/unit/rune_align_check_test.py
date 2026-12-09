"""Structural tests for the Rune edge guard; no Vulkan or Rust build needed."""

import importlib.util
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("rune_align_check", ROOT / "scripts/rune-align-check.py")
assert SPEC and SPEC.loader
CHECK = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = CHECK
SPEC.loader.exec_module(CHECK)


def element(path, rect, *, text=None, fill="#00000000", radius=0, border=None, clips=False):
    value = {"path": f"root/card{path}", "rect": rect, "fill": fill, "radius": radius}
    if text:
        value["text"] = text
    if border:
        value["borderColor"] = border
    if clips:
        value["clips"] = True
    return value


class AlignmentTests(unittest.TestCase):
    def test_nested_card_must_have_its_own_wrapper(self):
        rows = [
            element("", [0, 0, 200, 150], border="#ffffffff"),
            element("/#0", [0, 0, 200, 36]),
            element("/run", [0, 60, 200, 60]),
            element("/run/dot", [0, 66, 6, 6], fill="#ffffffff", radius=3),
            element("/run/text", [0, 66, 100, 20], text="Scout"),
        ]
        findings = CHECK.check_tree("room", {"elements": rows})
        self.assertTrue(any(row["path"].endswith("/run/text") and row["side"] == "left" for row in findings))
        rows = [
            element("", [0, 0, 200, 150], border="#ffffffff"),
            element("/#0", [0, 0, 200, 36]),
            element("/inset", [0, 60, 200, 60]),
            element("/inset/run", [12, 60, 188, 60]),
            element("/inset/run/text", [12, 66, 100, 20], text="Scout"),
        ]
        self.assertEqual(CHECK.check_tree("room", {"elements": rows}), [])

    def test_parent_index_tree_supports_differently_named_layout_paths(self):
        rows = [
            element("", [0, 0, 200, 150], border="#ffffffff"),
            element("/w", [0, 60, 200, 60]),
            element("/w/run", [0, 60, 188, 40], text="Scout"),
        ]
        rows[2]["rect"] = [12, 70, 100, 20]
        rows[2]["parent"] = 1
        rows[1]["parent"] = 0
        self.assertEqual(CHECK.check_tree("room", {"elements": rows}), [])

    def test_parent_index_tree_applies_even_when_not_a_plain_path_parent(self):
        rows = [
            element("", [0, 60, 200, 150], border="#ffffffff"),
            element("/w", [0, 60, 200, 60]),
        ]
        scout = element("/run", [0, 66, 100, 20], text="Scout")
        scout["parent"] = 0
        rows.append(scout)
        self.assertTrue(any(row["path"] == "root/card/run" and row["side"] == "left" for row in CHECK.check_tree("room", {"elements": rows})))

    def test_small_control_padding_is_not_required_to_be_twelve(self):
        rows = [
            element("", [0, 0, 200, 36], border="#ffffffff"),
            element("/text", [10, 8, 80, 20], text="Short label"),
        ]
        self.assertEqual(CHECK.check_tree("control", {"elements": rows}), [])

    def test_own_header_rect_is_ignored_but_its_text_is_checked(self):
        rows = [
            element("", [0, 0, 200, 100], border="#ffffffff"),
            element("/#0", [1, 1, 198, 36]),
            element("/#0/text", [11, 9, 160, 20], text="Title"),
            element("/#0/bad", [1, 9, 30, 20], text="bad"),
        ]
        paths = [row["path"] for row in CHECK.check_tree("dialog", {"elements": rows})]
        self.assertNotIn("root/card/#0", paths)
        self.assertIn("root/card/#0/bad", paths)

    def test_nested_card_and_outer_overflow_are_distinguished(self):
        rows = [
            element("", [0, 0, 200, 100], border="#ffffffff"),
            element("/inner", [1, 20, 198, 40], border="#ffffffff"),
            element("/inner/text", [11, 30, 30, 20], text="Inside inner"),
            element("/outer", [1, 70, 30, 20], text="Inside outer"),
        ]
        rows = CHECK.check_tree("nested", {"elements": rows})
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0]["path"], "root/card/outer")
        self.assertEqual(rows[0]["container"], "root/card")

    def test_deliberate_clip_between_card_and_text_is_ignored(self):
        rows = [
            element("", [0, 0, 200, 100], border="#ffffffff"),
            element("/clip", [1, 1, 198, 98], clips=True),
            element("/clip/text", [1, 80, 100, 20], text="Deliberately clipped"),
        ]
        self.assertEqual(CHECK.check_tree("clipped", {"elements": rows}), [])

    def test_baseline_forgets_gap_jitter_but_not_new_findings(self):
        import json
        import tempfile
        rows = [
            {"scene": "room", "path": "root/card/text", "side": "left", "gap_px": 1.01, "text": "Scout"},
        ]
        baseline = CHECK.keys(rows)
        rows[0]["gap_px"] = 1.0
        self.assertEqual(CHECK.keys(rows), baseline)
        self.assertNotEqual(CHECK.keys([*rows, {**rows[0], "side": "top"}]), baseline)
        with tempfile.TemporaryDirectory(prefix="rune-align-test-") as tmp:
            file = Path(tmp) / "baseline.json"
            file.write_text(json.dumps({"violations": rows}))
            self.assertEqual(CHECK.read_baseline(file), baseline)

        tree = ROOT / ".todo/room-align-current.json"
        if tree.exists():
            import json
            self.assertEqual(CHECK.check_tree("room", json.loads(tree.read_text())), [])


if __name__ == "__main__":
    unittest.main()
