import importlib.util
import tempfile
import unittest
from unittest.mock import patch
from types import SimpleNamespace
from pathlib import Path

spec = importlib.util.spec_from_file_location("check_jni", Path(__file__).with_name("check-jni.py"))
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


class JniDeclarationsTest(unittest.TestCase):
    def test_module_and_object_declarations_are_found(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "feature/android/src/main/java/Test.kt"
            source.parent.mkdir(parents=True)
            source.write_text("package test.feature\nclass Bridge { external fun nativeJoin(code: String) }\nobject Host { external fun nativeEvent() }")
            self.assertEqual(set(check.declarations(root)), {
                "Java_test_feature_Bridge_nativeJoin", "Java_test_feature_Host_nativeEvent"})

    def test_missing_export_fails_the_build_check(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "android/src/main/java/Bridge.kt"
            source.parent.mkdir(parents=True)
            source.write_text("package test.feature\nclass Bridge { external fun nativeJoin() }")
            args = SimpleNamespace(sources=root, nm="llvm-nm", libraries=[root / "bridge.so"])
            with patch("argparse.ArgumentParser.parse_args", return_value=args), patch("subprocess.check_output", return_value="000 T unrelated\n"):
                with self.assertRaisesRegex(SystemExit, "nativeJoin"):
                    check.main()

    def test_jni_escaping(self):
        self.assertEqual(check.mangle("test.a_b"), "test_a_1b")

    def test_no_externals_is_an_error(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaises(ValueError):
                check.declarations(Path(directory))


if __name__ == "__main__":
    unittest.main()
