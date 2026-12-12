import unittest
from pathlib import Path

from check_rust_review import FIELDS, missing_fields


class ReviewNotes(unittest.TestCase):
    template = (Path(__file__).resolve().parents[1] / ".github/pull_request_template.md").read_text()

    def test_blank_template_and_missing_body_fail(self):
        self.assertEqual(missing_fields(None), list(FIELDS))
        self.assertEqual(missing_fields(self.template), list(FIELDS))

    def test_each_field_requires_its_own_answer(self):
        for missing in FIELDS:
            body = self.template
            for field in FIELDS:
                value = "TBD" if field == missing else "None"
                body = body.replace("- " + field + ":", "- " + field + ": " + value)
            self.assertEqual(missing_fields(body.replace("\n", "\r\n")), [missing])

    def test_comment_is_not_an_answer(self):
        body = "\n".join(f"- {field}: <!-- None -->" for field in FIELDS)
        self.assertEqual(missing_fields(body), list(FIELDS))

    def test_explicit_notes(self):
        body = "\n".join(f"- {field}: No change" for field in FIELDS)
        self.assertEqual(missing_fields(body), [])


if __name__ == "__main__":
    unittest.main()
