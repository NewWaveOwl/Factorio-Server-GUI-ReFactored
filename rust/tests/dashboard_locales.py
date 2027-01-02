"""Live dashboard translations, using a disposable installation and scripted Factorio."""
import os
import re
import zipfile
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

from dashboard_content import configured
from dashboard_recovery import button, sign_in
from fixtures import SECRET


def localized(game, mods):
    configured(game, mods)
    root = game / "data/base/scenarios/versus/locale"
    for code, text in [
        ("en", "scenario-name=Versus\ndescription=Teams"),
        ("ru", "\ufeffscenario-name=Сражение\ndescription=Команды"),
        ("zh-CN", "scenario-name=对战"),
    ]:
        (root / code).mkdir(parents=True)
        (root / code / "versus.cfg").write_text(text, encoding="utf8")
    with zipfile.ZipFile(mods / "library_2.0.0.zip", "a") as archive:
        prefix = "library_2.0.0/scenarios/race/"
        archive.writestr(prefix + "description.json", '{"multiplayer-compatible":true}')
        archive.writestr(prefix + "control.lua", "")
        archive.writestr(prefix + "locale/ru/race.cfg", "scenario-name=Гонка")
        archive.writestr(prefix + "locale/zh/race.cfg", "scenario-name=竞速")


class Locales:
    def test_translation_keys(self):
        web = Path(__file__).resolve().parents[1] / "crates/web"
        messages = (web / "locales/dashboard.tsv").read_text(encoding="utf8").splitlines()
        labels = {row.split("\t")[0] for row in messages}
        # Labels passed to tr directly and through the shared Form component.
        pattern = r'(?:\btr\(\s*|<(?:forms::)?Form [^>]*? label=)"([^"]+)"'
        for source in (web / "src").rglob("*.rs"):
            with self.subTest(file=source.name):
                required = set(re.findall(pattern, source.read_text(encoding="utf8")))
                self.assertFalse(required - labels, required - labels)

    def test_scenario_translations(self):
        self.stage_host(content=localized)
        admin = self.launch_host()
        args = dict(new_server=True, pack={"base": "2.1.28", "library": "2.0.0"})
        result = self.world(admin, "discover", **args)
        entries = {row["id"]: row for row in result["catalog"]["scenarios"]}
        self.assertEqual(entries["base/versus"]["title"], "Versus")
        self.assertEqual(entries["base/versus"]["translations"]["zh"], {"title": "对战"})
        self.assertEqual(entries["base/versus"]["translations"]["ru"]["description"], "Команды")
        self.assertEqual(entries["library/race"]["translations"]["ru"]["title"], "Гонка")
        self.assertEqual(entries["library/race"]["translations"]["zh"]["title"], "竞速")
        self.assertEqual(self.world(admin, "discover", **args)["catalog"], result["catalog"])

    def test_dashboard_load_failure_language(self):
        self.imported()
        with sync_playwright() as p, p.chromium.launch(channel=os.getenv("TEST_CHROME_CHANNEL")) as browser:
            page = browser.new_page()
            page.route("**/refactored_web_bg.wasm", lambda route: route.abort())
            page.goto(self.base + "/play")
            alert = page.get_by_role("alert")
            expect(alert).to_contain_text("Unable to load the dashboard")
            for code, msg in [("ru", "Не удалось загрузить панель"), ("zh", "无法加载控制台")]:
                page.evaluate("code => localStorage.setItem('refactored.language', code)", code)
                page.reload()
                expect(alert).to_contain_text(msg)

    def test_translated_search_and_map_draft(self):
        self.stage_expansion(content=localized)
        self.launch_host()
        with sync_playwright() as p, p.chromium.launch(channel=os.getenv("TEST_CHROME_CHANNEL")) as browser:
            page = browser.new_page()
            page.set_default_timeout(15000)
            page.goto(self.base + "/play#server/" + self.a)
            sign_in(page)
            lang = page.locator("select.language")
            links = page.locator("nav a")
            links.nth(5).click()
            search = page.locator(".pack-tools input[type=search]")
            for code, term, title in [
                ("ru", "надземные рельсы", "Надземные рельсы"),
                ("zh", "品质", "品质"),
                ("zh", "Quality", "品质"),
                ("en", "elevated-rails", "Elevated Rails"),
            ]:
                lang.select_option(code)
                search.fill(term)
                expect(page.locator(".mod-pick b")).to_have_text([title])
            links.nth(6).click()
            button(page, "+ New map").click()
            page.get_by_label("Map name", exact=True).fill("Demo")
            page.get_by_label("coal size value", exact=True).fill("0.0004")
            button(page, "Enemies").click()
            page.get_by_label("Starting area value", exact=True).fill("1.234567")
            lang.select_option("ru")
            expect(button(page, "Враги")).to_have_attribute("aria-pressed", "true")
            expect(page.get_by_label("Значение · Размер начальной области", exact=True)).to_have_value("1.234567")
            button(page, "Ресурсы").click()
            expect(page.locator(".gen-grid:visible .slider-value").nth(1)).to_have_value("0.0004")
            with page.expect_request(lambda r: r.url.endswith("/world") and r.post_data_json.get("operation") == "create") as req:
                page.locator(".generator .next").click()
            settings = req.value.post_data_json["draft"]["settings"]
            self.assertEqual(settings["autoplace_controls"]["coal"]["size"], 0.0004)
            self.assertEqual(settings["starting_area"], 1.234567)
            notice = page.locator(".notice").first
            expect(notice).to_contain_text("Создано сохранение Map-Demo.zip.")
            lang.select_option("zh")
            expect(notice).to_contain_text("已创建 Map-Demo.zip。")
            lang.select_option("en")
            expect(notice).to_contain_text("Created Map-Demo.zip.")

    def test_builtin_languages(self):
        self.stage_host(content=localized)
        self.launch_host()
        with sync_playwright() as p, p.chromium.launch(channel=os.getenv("TEST_CHROME_CHANNEL")) as browser:
            page = browser.new_page(viewport={"width": 1450, "height": 920})
            page.set_default_timeout(15000)
            errors = []
            page.on("pageerror", lambda error: errors.append(str(error)))
            page.goto(self.base + "/play#server/" + self.a)
            lang = page.locator("select.language")
            lang.select_option("ru")
            button(page, "Войти").wait_for()
            page.reload()
            expect(lang).to_have_value("ru")
            page.locator('input[name="username"]').fill("owner")
            page.locator('input[name="password"]').first.fill(SECRET)
            button(page, "Войти").click()
            page.locator("nav a").first.wait_for()
            for code, html, overview, reports, fresh, width in [
                ("ru", "ru", "Обзор сервера", "Исследования", "Создать мир заново", 1450),
                ("zh", "zh-Hans", "服务器概览", "研究", "重新生成世界", 390),
                ("en", "en", "Server overview", "Research", "Regenerate world", 1366),
            ]:
                page.set_viewport_size({"width": width, "height": 930})
                lang.select_option(code)
                expect(page.locator("html")).to_have_attribute("lang", html)
                links = page.locator("nav a")
                expect(links.nth(4)).to_have_text(reports)
                for i in range(7):
                    links.nth(i).click()
                    expect(links.nth(i)).to_have_attribute("aria-current", "page")
                    if i == 0:
                        page.get_by_role("heading", name=overview).wait_for()
                    self.assertLessEqual(page.evaluate("document.documentElement.scrollWidth"), width)
                button(page, fresh).click()
                page.get_by_text("World.zip", exact=True).first.wait_for()
            page.locator(".server-picker select").select_option("create-server")
            page.locator(".world-name input").fill("Alpha")
            button(page, "Versus").wait_for()
            lang.select_option("ru")
            button(page, "Сражение").click()
            page.get_by_text("Команды", exact=True).wait_for()
            lang.select_option("zh")
            page.get_by_text("Teams", exact=True).wait_for()
            expect(page.locator(".world-name input")).to_have_value("Alpha")
            button(page, "自由游戏").click()
            button(page, "继续").click()
            button(page, "下一步").click()
            button(page, "资源").wait_for()
            lang.select_option("ru")
            button(page, "Ландшафт").click()
            button(page, "Продвинутые").click()
            lang.select_option("en")
            button(page, "Enemies").click()
            page.get_by_label("Starting area value", exact=True).fill("9")
            expect(page.locator(".number-error")).to_contain_text("Starting area")
            lang.select_option("ru")
            expect(page.locator(".number-error")).to_contain_text("Размер начальной области")
            button(page, "Враги").click()
            field = page.get_by_label("Значение · Размер начальной области", exact=True)
            expect(field).to_have_value("9")
            field.fill("1.25")
            expect(page.locator(".number-error")).to_have_count(0)
            lang.select_option("zh")
            button(page, "敌人").click()
            expect(page.get_by_label("初始区域大小 数值", exact=True)).to_have_value("1.25")
            self.assertEqual(errors, [])

            viewer = browser.new_page()
            viewer.set_default_timeout(12000)
            viewer.goto(self.base + "/play#server/" + self.a)
            button(viewer, "Open viewer").click()
            for code, heading in [("ru", "Обзор сервера"), ("zh", "服务器概览"), ("en", "Server overview")]:
                viewer.locator("select.language").select_option(code)
                viewer.get_by_role("heading", name=heading).wait_for()
                expect(viewer.locator(".commands")).to_have_count(0)
