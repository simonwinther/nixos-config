"""Theme changes find matching images in bundled and shared wallpaper folders."""
from contextlib import contextmanager
import shutil
import subprocess
import unittest
from unittest.mock import patch

import test_desktop as base


class ThemeWallpaperTests(unittest.TestCase):
    def setUp(self):
        base.DesktopTests.setUp(self)
        self.data.mkdir(parents=True)
        (self.data / "wallpapers").symlink_to(base.ROOT / "dotfiles/wallpapers/.local/share/wallpapers")

    tearDown = base.DesktopTests.tearDown

    @contextmanager
    def adapter(self):
        ctl = base.ctl
        with patch.object(ctl, "run"), patch.object(ctl, "restart"), \
                patch.object(ctl, "apply_appearance"), patch.object(ctl, "wallpaper") as apply:
            yield ctl, apply

    def local_theme(self):
        source = self.data / "desktop/themes/custom"
        source.mkdir(parents=True)
        shutil.copyfile(self.config / "desktop/themes/tokyoled/colors.toml", source / "colors.toml")
        return source

    def test_shared_libraries_replace_a_previous_themes_wallpaper(self):
        for name, image in (("tokyoled", "tokyoled/digital-art/background.png"),
                            ("forest-green", "forest-green/1-FG.jpg")):
            with self.subTest(theme=name), self.adapter() as (component, apply):
                base.ctl.save_state({"theme": "catppuccin-latte", "wallpaper": "/previous.png"})
                component.theme(["set", name])
                apply.assert_called_once_with(["set", str((self.data / "wallpapers" / image).resolve())])

    def test_existing_choice_in_a_nested_shared_folder_stays_selected(self):
        image = next((self.data / "wallpapers/tokyoled/space").iterdir()).resolve()
        with self.adapter() as (component, apply):
            base.ctl.save_state({"wallpaper": str(image)})
            component.theme(["set", "tokyoled"])
            apply.assert_called_once_with(["set", str(image)])

    def test_nested_bundled_images_are_found_and_metadata_is_ignored(self):
        source = self.local_theme()
        backgrounds = source / "backgrounds"
        nested = backgrounds / "landscapes"
        nested.mkdir(parents=True)
        (backgrounds / "0-readme.txt").write_text("Wallpaper credits")
        image = nested / "1-image.JPG"
        image.write_bytes(b"image fixture; renderer is mocked")
        with self.adapter() as (component, apply):
            base.ctl.save_state({"wallpaper": "/previous.png"})
            component.theme(["set", "custom"])
            apply.assert_called_once_with(["set", str(image)])

    def test_themes_without_images_keep_the_current_wallpaper(self):
        self.local_theme()
        with self.adapter() as (component, apply):
            base.ctl.save_state({"wallpaper": "/previous.png"})
            component.theme(["set", "custom"])
            apply.assert_not_called()
            self.assertEqual(base.ctl.state()["wallpaper"], "/previous.png")

    def test_preparation_does_not_apply_a_wallpaper(self):
        for name in ("tokyoled", "forest-green", "catppuccin-latte"):
            with self.subTest(theme=name), self.adapter() as (component, apply):
                base.ctl.save_state({"wallpaper": "/previous.png"})
                component.theme(["set", name, "--no-reload"])
                apply.assert_not_called()
                self.assertEqual(base.ctl.state()["wallpaper"], "/previous.png")

    @contextmanager
    def renderer(self, replies, *, expire=False):
        ctl = base.ctl
        replies = iter(replies)
        now = [0.0]
        latest = [""]
        queried = [False]

        def run(command, **kwargs):
            if command == ["awww", "query"]:
                latest[0] = next(replies, latest[0])
                if expire and not queried[0]:
                    now[0] += 10
                queried[0] = True
                return subprocess.CompletedProcess(command, 0, latest[0])
            return subprocess.CompletedProcess(command, 0, "")

        def sleep(seconds):
            now[0] += seconds

        with patch.object(ctl, "run", side_effect=run) as calls, \
                patch.object(ctl.time, "monotonic", side_effect=lambda: now[0]), \
                patch.object(ctl.time, "sleep", side_effect=sleep):
            yield ctl, calls

    def test_renderer_waits_for_the_requested_image(self):
        old = ': eDP-1: 1600x900, scale: 1.2, currently displaying: image: /previous.png\n'
        current = old.replace('/previous.png', '/chosen.png')
        with self.renderer([old, current]) as (component, calls):
            component.apply_wallpaper(["awww", "img", "--transition-type", "any"], "/chosen.png", None, 2)
            self.assertEqual(sum(call.args[0][1] == "img" for call in calls.call_args_list), 1)

    def test_renderer_accepts_the_canonical_path_of_a_symlinked_image(self):
        target = self.data / "target.png"
        target.write_bytes(b"")
        link = self.data / "link.png"
        link.symlink_to(target)
        current = f': eDP-1: 1600x900, scale: 1.2, currently displaying: image: {target.resolve()}\n'
        with self.renderer([current]) as (component, calls):
            component.apply_wallpaper(["awww", "img", "--transition-type", "none"], str(link), None, 2)
            self.assertEqual(sum(call.args[0][1] == "img" for call in calls.call_args_list), 1)

    def test_renderer_retries_a_rejected_image_without_a_transition(self):
        old = ': eDP-1: 1600x900, scale: 1.2, currently displaying: image: /previous.png\n'
        current = old.replace('/previous.png', '/chosen.png')
        with self.renderer([old, current], expire=True) as (component, calls):
            command = ["awww", "img", "--transition-type", "any"]
            component.apply_wallpaper(command, "/chosen.png", None, 2)
            self.assertEqual([call.args[0] for call in calls.call_args_list if call.args[0][1] == "img"],
                             [[*command, "/chosen.png"], ["awww", "img", "--transition-type", "none", "/chosen.png"]])
            self.assertEqual(command[-1], "any")

    def test_renderer_checks_only_the_requested_output(self):
        outputs = (': eDP-1: 1600x900, scale: 1.2, currently displaying: image: /chosen.png\n'
                   ': HDMI-A-1: 1920x1080, scale: 1, currently displaying: image: /previous.png\n')
        with self.renderer([outputs]) as (component, calls):
            component.apply_wallpaper(["awww", "img", "--transition-type", "any", "--outputs", "eDP-1"],
                                      "/chosen.png", "eDP-1", 2)
            self.assertEqual(sum(call.args[0][1] == "img" for call in calls.call_args_list), 1)

    def test_renderer_rejects_a_brief_success_followed_by_a_cached_old_image(self):
        old = ': eDP-1: 1600x900, scale: 1.2, currently displaying: image: /previous.png\n'
        current = old.replace('/previous.png', '/chosen.png')
        with self.renderer([current, old]) as (component, _):
            with self.assertRaisesRegex(ValueError, "did not display"):
                component.apply_wallpaper(["awww", "img", "--transition-type", "any"], "/chosen.png", None, 2)

    def test_renderer_reports_failure_when_an_output_keeps_the_old_image(self):
        outputs = (': eDP-1: 1600x900, scale: 1.2, currently displaying: image: /chosen.png\n'
                   ': HDMI-A-1: 1920x1080, scale: 1, currently displaying: image: /previous.png\n')
        with self.renderer([outputs, outputs], expire=True) as (component, _):
            with self.assertRaisesRegex(ValueError, "did not display"):
                component.apply_wallpaper(["awww", "img", "--transition-type", "any"], "/chosen.png", None, 2)

    def test_output_choice_preserves_default_and_global_choice_clears_overrides(self):
        ctl = base.ctl
        first, second = (self.data / name for name in ("first.png", "second.png"))
        first.touch()
        second.touch()
        with patch.object(ctl, "run", return_value=subprocess.CompletedProcess([], 0, "")), \
                patch.object(ctl, "apply_wallpaper") as apply:
            ctl.wallpaper(["set", str(first)])
            ctl.wallpaper(["set", str(second), "DP-1"])
            self.assertEqual(apply.call_args.args[2], "DP-1")
            self.assertEqual(ctl.state()["wallpaper"], str(first))
            self.assertEqual(ctl.state()["wallpapers"], {"*": str(first), "DP-1": str(second)})
            self.assertEqual((self.state / "background").resolve(), first)
            ctl.wallpaper(["set", str(second)])
            self.assertEqual(ctl.state()["wallpapers"], {"*": str(second)})
            self.assertEqual((self.state / "background").resolve(), second)

    def test_restore_uses_wildcard_without_overwriting_legacy_or_missing_choices(self):
        ctl = base.ctl
        first, second = (self.data / name for name in ("first.png", "second.png"))
        first.touch()
        second.touch()
        ctl.save_state({"wallpaper": str(second), "wallpapers": {
            "*": str(first), "DP-1": str(second), "DP-2": "/missing.png"}})
        original = (self.state / "state.json").read_bytes()
        with patch.object(ctl, "run", return_value=subprocess.CompletedProcess([], 0, "")) as run, \
                patch.object(ctl, "apply_wallpaper") as apply:
            ctl.wallpaper(["restore"])
            self.assertEqual(apply.call_args.args[1], first)
            self.assertEqual((self.state / "background").resolve(), first)
            first.unlink()
            ctl.wallpaper(["restore"])
            self.assertEqual(apply.call_count, 1)
            images = [call.args[0] for call in run.call_args_list if call.args[0][1] == "img"]
            self.assertEqual(images, [["awww", "img", "--outputs", "DP-1", "--transition-type", "none", second]] * 2)
        self.assertEqual((self.state / "state.json").read_bytes(), original)

    def test_unavailable_managed_daemon_falls_back_and_waits_for_readiness(self):
        ctl = base.ctl
        image = self.data / "wallpapers/tokyoled/digital-art/background.png"
        failed = subprocess.CompletedProcess([], 1)
        ready = subprocess.CompletedProcess([], 0)
        with patch.object(ctl, "run", side_effect=[failed, failed, failed, ready]) as run, \
                patch.object(ctl, "background") as launch, patch.object(ctl.time, "sleep") as sleep, \
                patch.object(ctl, "apply_wallpaper") as apply:
            ctl.wallpaper(["set", str(image)])
        self.assertEqual(run.call_args_list[1].args[0], ["systemctl", "--user", "start", "desktop-awww.service"])
        launch.assert_called_once_with(["awww-daemon", "--no-cache"])
        sleep.assert_called_once_with(.05)
        apply.assert_called_once()
        self.assertEqual((self.state / "background").resolve(), image.resolve())

    def test_unready_fallback_daemon_does_not_change_wallpaper_state(self):
        ctl = base.ctl
        image = self.data / "wallpapers/tokyoled/digital-art/background.png"
        ctl.save_state({"wallpaper": "/previous.png"})
        with patch.object(ctl, "run", return_value=subprocess.CompletedProcess([], 1)), \
                patch.object(ctl, "background") as launch, patch.object(ctl.time, "sleep"), \
                self.assertRaisesRegex(ValueError, "did not become ready"):
            ctl.wallpaper(["set", str(image)])
        launch.assert_called_once_with(["awww-daemon", "--no-cache"])
        self.assertEqual(ctl.state()["wallpaper"], "/previous.png")
        self.assertFalse((self.state / "background").is_symlink())

    def test_failed_render_does_not_publish_the_new_wallpaper(self):
        image = self.data / "wallpapers/tokyoled/digital-art/background.png"
        with patch.object(base.ctl, "run", return_value=subprocess.CompletedProcess([], 0, "")), \
                patch.object(base.ctl, "apply_wallpaper", side_effect=ValueError("did not display")):
            base.ctl.save_state({"wallpaper": "/previous.png"})
            with self.assertRaisesRegex(ValueError, "did not display"):
                base.ctl.wallpaper(["set", str(image)])
            self.assertEqual(base.ctl.state()["wallpaper"], "/previous.png")

    def test_regular_background_file_blocks_render_before_state_changes(self):
        image = self.data / "wallpapers/tokyoled/digital-art/background.png"
        base.ctl.save_state({"wallpaper": "/previous.png"})
        (self.state / "background").write_bytes(b"keep")
        with patch.object(base.ctl, "run") as run:
            with self.assertRaisesRegex(ValueError, "Refusing to replace"):
                base.ctl.wallpaper(["set", str(image)])
            run.assert_not_called()
        self.assertEqual((self.state / "background").read_bytes(), b"keep")
        self.assertEqual(base.ctl.state()["wallpaper"], "/previous.png")


if __name__ == "__main__":
    unittest.main()
