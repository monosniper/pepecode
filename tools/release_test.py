#!/usr/bin/env python3
"""Проверяет сценарии выпуска, сборки и установки: tools/release.py, tools/release.sh, install.sh,
сборку одной грамматики в tools/grammars.py. Вместо gh, minisign и curl у release.sh - подставные программы: в сеть ничего не уходит."""
import base64
import fcntl
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import tarfile
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
NUMBER = "1.2.0-beta.3"
NAME = f"pepe-{NUMBER}-x86_64-linux"
RELEASE_KEY = re.search('PUBLIC_KEY: &str = "([^"]*)"',
                        (ROOT / "crates/lib/src/updates/public_key.rs").read_text()).group(1)
CHANGELOG = f"# Список изменений\n\n## {NUMBER} - 2026-12-21\n\n- Первое\n- Второе,\n  длинное\n\n## 1.1.0 - 2026-01-02\n\n- Старое\n"


def run(*command, **options):
    return subprocess.run([str(word) for word in command], capture_output=True, text=True, **options)


def script(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f"#!/bin/sh\n{text}\n")
    path.chmod(0o755)


def make_archive(directory, printed, name=NAME):
    """Архив выпуска, программа которого печатает `printed`."""
    source = directory / name
    script(source / "pepe", f"echo '{printed}'")
    (source / "grammars").mkdir()
    (source / "grammars/rust.so").write_text("грамматика")
    shutil.copy(ROOT / "assets/pepe.desktop", source)
    shutil.copytree(ROOT / "assets/icons", source / "icons")
    archive = directory / f"{name}.tar.gz"
    with tarfile.open(archive, "w:gz") as tar:
        tar.add(source, name)
    shutil.rmtree(source)
    return archive


class Directory(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.dir = pathlib.Path(temporary.name)


class Grammar(Directory):
    def test_compiler_is_taken_with_its_arguments(self):
        source = self.dir / "source"
        source.mkdir()
        (source / "parser.c").write_text("int answer(void) { return ANSWER; }\n")
        code = ("import grammars, pathlib, sys; "
                "grammars.build('own', pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]))")
        for compiler, reason in [("cc -DANSWER=1", None), ("env 'cc' -DANSWER=1", None),
                                 ("нет-такого-cc -DANSWER=1", "программы нет-такого-cc нет")]:
            result = run("python3", "-c", code, source, self.dir, cwd=ROOT / "tools",
                         env={**os.environ, "CC": compiler, "PYTHONDONTWRITEBYTECODE": "1"})
            library = self.dir / "own.so"
            self.assertEqual(library.exists(), reason is None, (compiler, result.stderr))
            self.assertIn(reason or "", result.stderr)
            library.unlink(missing_ok=True)


class Helper(Directory):
    def helper(self, *arguments):
        return run("python3", ROOT / "tools/release.py", *arguments)

    def test_numbers_are_compared_by_semver(self):
        numbers = ["0.0.2", "1.0.0-alpha", "1.0.0-beta", "1.0.0-beta.2", "1.0.0-beta.10", "1.0.0",
                   "1.0.1", "1.1.0", "2.0.0-beta.1", "2.0.0"]
        for index, number in enumerate(numbers):
            for other, previous in enumerate(numbers):
                result = self.helper("newer", number, previous)
                self.assertEqual(result.returncode == 0, index > other, (number, previous))
        self.assertEqual(self.helper("newer", "1.0.0", "").returncode, 0)
        for wrong in ["1.0", "v1.0.0", "1.0.0/..", "1.0.0-"]:
            self.assertNotEqual(self.helper("newer", wrong, "0.1.0").returncode, 0, wrong)

    def test_section_needs_a_date_and_changes_and_the_first_place(self):
        changelog = self.dir / "CHANGELOG.md"
        for text, reason in [
            (CHANGELOG.replace(" - 2026-12-21", ""), "нет даты"),
            (CHANGELOG.replace(NUMBER, "9.0.0"), "верхний раздел"),
            (f"## {NUMBER} - 2026-12-21\n", "ни одного пункта"),
            ("", "верхний раздел"),
        ]:
            changelog.write_text(text)
            result = self.helper("changes", NUMBER, changelog)
            self.assertNotEqual(result.returncode, 0, text)
            self.assertIn(reason, result.stderr)
        changelog.write_text(CHANGELOG)
        self.assertEqual(self.helper("changes", NUMBER, changelog).stdout, "- Первое\n- Второе, длинное\n")

    def test_description_tells_the_archive_and_the_changes(self):
        archive, changelog = self.dir / "a.tar.gz", self.dir / "CHANGELOG.md"
        archive.write_bytes(b"12345")
        changelog.write_text(CHANGELOG)
        result = self.helper("describe", NUMBER, archive, "https://example.invalid/a", changelog)
        self.assertEqual(json.loads(result.stdout), {
            "version": NUMBER, "url": "https://example.invalid/a", "size": 5,
            "sha256": hashlib.sha256(b"12345").hexdigest(),
            "releases": [
                {"version": NUMBER, "date": "2026-12-21", "changes": ["Первое", "Второе, длинное"]},
                {"version": "1.1.0", "date": "2026-01-02", "changes": ["Старое"]},
            ],
        })

    def test_new_glibc_is_refused(self):
        script(self.dir / "bin/objdump", 'echo "x GLIBC_2.2.5 GLIBC_2.35 y"')
        environment = {**os.environ, "PATH": f"{self.dir}/bin:{os.environ['PATH']}"}
        for limit, code in [("2.35", 0), ("2.36", 0), ("2.34", 1), ("2.9", 1)]:
            result = run("python3", ROOT / "tools/release.py", "glibc", limit, "x", env=environment)
            self.assertEqual(result.returncode, code, limit)


GH = r'''
echo "gh $*" >> "$FAKE/calls"
case "$1 $2" in
    'release view')
        case $3 in
            --repo)
                [ -s "$FAKE/latest" ] || { echo 'release not found' >&2; exit 1; }
                cat "$FAKE/latest" ;;
            *) cat "$FAKE/draft" ;;
        esac ;;
    'release download')
        while [ "$1" != --dir ]; do shift; done
        cp "$FAKE"/*.tar.gz "$2" ;;
    'attestation verify') [ ! -e "$FAKE/foreign" ] ;;
    'release upload')
        cp "$4" "$FAKE/uploaded.json"
        test -f "$5" ;;
    'release edit') ;;
    *) exit 3 ;;
esac'''
MINISIGN = r'''
echo "minisign $*" >> "$FAKE/calls"
case $1 in
    -S) touch "$5.minisig" ;;
    -V) [ "$4" = RWtest ] ;;
esac'''
CURL = r'''
echo "curl $*" >> "$FAKE/calls"
[ -e "$FAKE/stale" ] && { echo '{}' > "$3"; exit; }
cp "$FAKE/uploaded.json" "$3"'''


class Release(Directory):
    def setUp(self):
        super().setUp()
        self.fake, self.project = self.dir / "fake", self.dir / "project"
        for name, text in [("gh", GH), ("minisign", MINISIGN), ("curl", CURL)]:
            script(self.dir / "bin" / name, text)
        (self.project / "tools").mkdir(parents=True)
        for name in ["release.sh", "release.py"]:
            shutil.copy(ROOT / "tools" / name, self.project / "tools")
        (self.project / "CHANGELOG.md").write_text(CHANGELOG)
        (self.project / "Cargo.toml").write_text(f'[workspace.package]\nversion = "{NUMBER}"\nedition = "2024"\n')
        key = self.project / "crates/lib/src/updates/public_key.rs"
        key.parent.mkdir(parents=True)
        key.write_text('pub const PUBLIC_KEY: &str = "RWtest";\n')
        self.git("init", "-q", "-b", "main")
        run("git", "init", "-q", "--bare", self.dir / "origin", check=True)
        self.git("remote", "add", "origin", self.dir / "origin")
        self.fake.mkdir()
        (self.fake / "draft").write_text("true\n")
        (self.fake / "latest").write_text("v1.2.0-beta.2\n")
        (self.dir / "key").write_text("секрет")
        self.commit()

    def git(self, *arguments):
        identity = ["-c", "user.name=pepe", "-c", "user.email=pepe@localhost"]
        return run("git", *identity, *arguments, cwd=self.project, check=True).stdout.strip()

    def commit(self):
        """Коммит с меткой версии на GitHub и архив, собранный из него."""
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "версия")
        self.git("tag", "-f", f"v{NUMBER}")
        self.git("push", "-q", "-f", "origin", f"v{NUMBER}")
        self.archive(f"pepe {NUMBER} ({self.git('rev-parse', 'HEAD')[:9]})")

    def archive(self, printed):
        make_archive(self.fake, printed)

    def release(self, *arguments):
        environment = {**os.environ, "PATH": f"{self.dir}/bin:{os.environ['PATH']}", "FAKE": str(self.fake),
                       "PEPE_RELEASE_KEY": str(self.dir / "key"), "PEPE_RELEASE_PAUSE": "0"}
        return run("sh", self.project / "tools/release.sh", *arguments, env=environment)

    def calls(self):
        calls = self.fake / "calls"
        return calls.read_text().splitlines() if calls.exists() else []

    def assert_refused(self, reason):
        result = self.release()
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn(reason, result.stderr)
        opened = [call for call in self.calls() if "upload" in call or "edit" in call]
        self.assertEqual(opened, [])

    def test_checked_draft_is_signed_and_opened(self):
        result = self.release()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        calls = self.calls()
        verify = next(call for call in calls if "attestation" in call)
        self.assertIn(f"--source-digest {self.git('rev-parse', 'HEAD')}", verify)
        self.assertIn("--signer-workflow monosniper/pepecode/.github/workflows/release.yml", verify)
        order = [" ".join(call.split()[:3]) for call in calls]
        steps = ["gh attestation verify", "gh release upload", "gh release edit"]
        self.assertEqual([step for step in order if step in steps], steps)
        edit = next(call for call in calls if "release edit" in call)
        for option in ["--draft=false", "--prerelease=false", "--latest"]:
            self.assertIn(option, edit)
        description = json.loads((self.fake / "uploaded.json").read_text())
        archive = (self.fake / f"{NAME}.tar.gz").read_bytes()
        self.assertEqual(description["sha256"], hashlib.sha256(archive).hexdigest())
        address = f"https://github.com/monosniper/pepecode/releases/download/v{NUMBER}/{NAME}.tar.gz"
        self.assertEqual(description["url"], address)

    def test_check_changes_nothing(self):
        (self.dir / "key").unlink()
        self.assertEqual(self.release("--check").returncode, 0)
        changed = [call for call in self.calls() if "upload" in call or "edit" in call or "-S" in call]
        self.assertEqual(changed, [])

    def test_first_release_has_no_previous(self):
        (self.fake / "latest").write_text("")
        self.assertEqual(self.release().returncode, 0)

    def test_number_must_grow(self):
        for latest in [NUMBER, "1.2.0", "2.0.0-beta.1"]:
            (self.fake / "latest").write_text(f"v{latest}\n")
            self.assert_refused("не выше последнего")

    def test_tag_must_be_on_github_and_on_the_same_commit(self):
        self.git("commit", "-q", "--allow-empty", "-m", "ещё")
        self.git("tag", "-f", f"v{NUMBER}")
        self.assert_refused("метка")
        self.git("tag", "-d", f"v{NUMBER}")
        self.assert_refused("нет метки")

    def test_opened_release_is_not_touched(self):
        (self.fake / "draft").write_text("false\n")
        self.assert_refused("уже открыт")

    def test_foreign_archive_is_refused(self):
        (self.fake / "foreign").touch()
        self.assert_refused("архив собран не из")

    def test_program_must_name_the_version_and_the_commit(self):
        commit = self.git("rev-parse", "HEAD")[:9]
        for printed in [f"pepe 9.9.9 ({commit})", f"pepe {NUMBER} (0123456)", f"pepe {NUMBER}",
                        f"pepe {NUMBER} ({commit}-dirty)"]:
            self.archive(printed)
            self.assert_refused("программа называет себя")

    def test_changelog_must_be_ready(self):
        (self.project / "CHANGELOG.md").write_text(CHANGELOG.replace(" - 2026-12-21", ""))
        self.commit()
        self.assert_refused("список изменений не готов")

    def test_public_key_must_be_written_and_match(self):
        key = self.project / "crates/lib/src/updates/public_key.rs"
        for text, reason in [("", "не вписан"), ("RWother", "подпись не сходится")]:
            key.write_text(f'pub const PUBLIC_KEY: &str = "{text}";\n')
            self.commit()
            self.assert_refused(reason)

    def test_missing_secret_key_is_reported(self):
        (self.dir / "key").unlink()
        self.assert_refused("нет секретного ключа")

    def test_other_description_at_the_address_is_reported(self):
        (self.fake / "stale").touch()
        result = self.release()
        self.assertEqual(result.returncode, 1)
        self.assertIn("другое описание", result.stderr)


class Install(Directory):
    def setUp(self):
        super().setUp()
        self.home = self.dir / "home"
        self.home.mkdir()
        self.command = self.home / ".local/bin/pepe"
        self.versions = self.home / ".local/share/pepe/versions"

    def install(self, *arguments, **variables):
        environment = {"PATH": os.environ["PATH"], "HOME": str(self.home), **variables}
        return run("sh", ROOT / "install.sh", *arguments, env=environment)

    def version(self):
        return run(self.command, "--version").stdout.strip()

    def assert_refused(self, result, reason):
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn(reason, result.stderr)
        if self.versions.exists():
            unfinished = [path.name for path in self.versions.iterdir() if path.name.startswith(".") and path.name != ".lock"]
            self.assertEqual(unfinished, [])

    def test_archive_becomes_the_command_with_a_launcher(self):
        archive = make_archive(self.dir, f"pepe {NUMBER} (0123abc)")
        result = self.install("--archive", archive)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.command.readlink(), self.versions / NUMBER / "pepe")
        self.assertEqual(self.version(), f"pepe {NUMBER} (0123abc)")
        self.assertTrue((self.versions / NUMBER / "grammars/rust.so").exists())
        self.assertEqual({path.name for path in self.versions.iterdir()}, {NUMBER, ".lock"})
        launcher = (self.home / ".local/share/applications/pepe.desktop").read_text()
        self.assertIn(f'Exec="{self.command}" %f', launcher)
        self.assertIn("MimeType=", launcher)
        icons = self.home / ".local/share/icons/hicolor"
        for size in ["256x256", "512x512"]:
            self.assertTrue((icons / size / "apps/pepe.png").exists(), size)

    def test_broken_version_is_replaced_and_a_good_one_is_kept(self):
        archive = make_archive(self.dir, f"pepe {NUMBER} (0123abc)")
        self.install("--archive", archive)
        kept = self.versions / NUMBER / "метка"
        kept.touch()
        self.assertEqual(self.install("--archive", archive).returncode, 0)
        self.assertTrue(kept.exists())
        (self.versions / NUMBER / "pepe").write_text("")
        self.assertEqual(self.install("--archive", archive).returncode, 0)
        self.assertEqual(self.version(), f"pepe {NUMBER} (0123abc)")

    def test_other_installation_is_waited_for(self):
        archive = make_archive(self.dir, f"pepe {NUMBER} (0123abc)")
        self.versions.mkdir(parents=True)
        script(self.dir / "bin/flock", f'[ "$1 $2" = "-w 60" ] && exec {shutil.which("flock")} -n "$3"')
        path = f"{self.dir}/bin:{os.environ['PATH']}"
        with open(self.versions / ".lock", "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            result = self.install("--archive", archive, PATH=path)
            self.assert_refused(result, "другая установка ещё идёт")
            self.assertFalse(self.command.exists())
        self.assertEqual(self.install("--archive", archive).returncode, 0)

    def test_file_of_someone_else_is_not_replaced(self):
        script(self.command, "echo чужая")
        archive = make_archive(self.dir, f"pepe {NUMBER} (0123abc)")
        self.assert_refused(self.install("--archive", archive), "чужой файл")
        self.assertEqual(self.version(), "чужая")

    def test_archive_that_does_not_start_is_refused(self):
        archive = make_archive(self.dir, "pepe ../x")
        self.assert_refused(self.install("--archive", archive), "не назвала свой номер")
        archive.write_text("не архив")
        self.assert_refused(self.install("--archive", archive), "не распакован")
        self.assertFalse(self.command.exists())

    def publish(self):
        """Архив и его описание, составленное сценарием выпуска, с подписью "подпись"."""
        archive = make_archive(self.dir, f"pepe {NUMBER} (0123abc)")
        changelog, latest = self.dir / "CHANGELOG.md", self.dir / "latest.json"
        changelog.write_text(CHANGELOG)
        description = run("python3", ROOT / "tools/release.py", "describe", NUMBER, archive, archive.as_uri(), changelog)
        latest.write_text(description.stdout)
        (self.dir / "latest.json.minisig").write_text("подпись")
        return archive, latest

    def install_latest(self, latest):
        """Ставит версию из описания `latest`. Подставной minisign сверяет ключ и принимает подпись,
        в которой стоит "подпись"."""
        script(self.dir / "bin/minisign", '[ "$1" = -Vqm ] && [ "$3" = -x ] && [ "$5" = -P ] || exit 3\n'
               f'[ "$6" = {RELEASE_KEY} ] && [ -f "$2" ] && grep -q "^подпись$" "$4"')
        return self.install(PEPE_UPDATE_URL=latest.as_uri(), PATH=f"{self.dir}/bin:{os.environ['PATH']}")

    def test_release_is_downloaded_and_its_sum_checked(self):
        archive, latest = self.publish()
        result = self.install_latest(latest)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("Подпись", result.stderr)
        self.assertEqual(self.version(), f"pepe {NUMBER} (0123abc)")
        archive.write_bytes(archive.read_bytes() + b"x")
        self.assert_refused(self.install_latest(latest), "сумма не сошлась")
        self.assert_refused(self.install_latest(self.dir / "missing.json"), "не скачано")

    def test_foreign_signature_is_refused(self):
        _, latest = self.publish()
        signature = self.dir / "latest.json.minisig"
        signature.write_text("чужая")
        self.assert_refused(self.install_latest(latest), "подпись описания не сошлась")
        signature.unlink()
        self.assert_refused(self.install_latest(latest), "подпись описания не скачана")
        self.assertFalse(self.command.exists())

    def path_without(self, name):
        """PATH машины без программы `name`: её каталог заменён ссылками на всё остальное из него."""
        directories = []
        for index, directory in enumerate(os.environ["PATH"].split(":")):
            if os.path.lexists(pathlib.Path(directory) / name):
                source, directory = pathlib.Path(directory), self.dir / f"path-{index}"
                directory.mkdir()
                for program in source.iterdir():
                    if program.name != name:
                        (directory / program.name).symlink_to(program)
            directories.append(str(directory))
        return ":".join(directories)

    def test_without_minisign_the_signature_is_checked_by_openssl(self):
        _, latest = self.publish()
        key, message, signature = self.dir / "key.pem", self.dir / "digest", self.dir / "signature"
        run("openssl", "genpkey", "-algorithm", "ed25519", "-out", key, check=True)
        public = subprocess.run(["openssl", "pkey", "-in", key, "-pubout", "-outform", "DER"],
                                capture_output=True, check=True).stdout[-32:]
        message.write_bytes(hashlib.blake2b(latest.read_bytes()).digest())
        run("openssl", "pkeyutl", "-sign", "-inkey", key, "-rawin", "-in", message, "-out", signature, check=True)

        def encoded(kind, data):
            return base64.b64encode(kind + b"12345678" + data).decode()

        (self.dir / "latest.json.minisig").write_text(
            f"untrusted comment: x\n{encoded(b'ED', signature.read_bytes())}\ntrusted comment: x\nx\n")
        installer = self.dir / "install.sh"
        text = (ROOT / "install.sh").read_text()
        installer.write_text(text.replace(RELEASE_KEY, encoded(b"Ed", public)))
        environment = {"PATH": self.path_without("minisign"), "HOME": str(self.home),
                       "PEPE_UPDATE_URL": latest.as_uri()}
        result = run("sh", installer, env=environment)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.version(), f"pepe {NUMBER} (0123abc)")
        own_key = self.install(PEPE_UPDATE_URL=latest.as_uri(), PATH=environment["PATH"])
        self.assert_refused(own_key, "подпись описания не сошлась")
        latest.write_text(latest.read_text() + "\n")
        self.assert_refused(run("sh", installer, env=environment), "подпись описания не сошлась")

    def test_unchecked_signature_stops_the_installation(self):
        _, latest = self.publish()
        script(self.dir / "bin/openssl", "exit 1")
        path = f"{self.dir}/bin:{self.path_without('minisign')}"
        self.assert_refused(self.install(PEPE_UPDATE_URL=latest.as_uri(), PATH=path), "нужна программа minisign")
        self.assertFalse(self.command.exists())

    def test_description_is_read_with_any_indent(self):
        _, latest = self.publish()
        latest.write_text(json.dumps(json.loads(latest.read_text()), ensure_ascii=False, indent=4))
        self.assertEqual(self.install_latest(latest).returncode, 0)

    def test_other_systems_are_refused(self):
        script(self.dir / "bin/uname", '[ "$1" = -s ] && echo Linux || echo aarch64')
        path = f"{self.dir}/bin:{os.environ['PATH']}"
        self.assert_refused(self.install(PATH=path), "только для Linux x86_64")

    def test_wrong_arguments_explain_themselves(self):
        for arguments in [["--archive"], ["--source", "x"], ["--other"]]:
            result = self.install(*arguments)
            self.assertEqual(result.returncode, 2, arguments)
            self.assertIn("запуск:", result.stderr)

    def test_source_build_leaves_the_release_alone(self):
        project = self.dir / "project"
        (project / "tools").mkdir(parents=True)
        shutil.copy(ROOT / "install.sh", project)
        shutil.copytree(ROOT / "assets", project / "assets")
        script(self.dir / "bin/cargo", 'echo "$* $PEPE_COMMIT" >> "$HOME/cargo"')
        self.install("--archive", make_archive(self.dir, f"pepe {NUMBER} (0123abc)"))
        environment = {"PATH": f"{self.dir}/bin:{os.environ['PATH']}", "HOME": str(self.home)}
        result = run("sh", project / "install.sh", "--source", env=environment)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.version(), f"pepe {NUMBER} (0123abc)")
        command = self.command.with_name("pepe-dev")
        self.assertEqual(command.readlink(), project / "target/release/pepe")
        launcher = (self.home / ".local/share/applications/pepe-dev.desktop").read_text()
        self.assertIn(f'Exec="{command}" %f', launcher)
        self.assertIn("Icon=pepe-dev", launcher)
        self.assertNotIn("MimeType", launcher)


if __name__ == "__main__":
    unittest.main()
