import argparse
import json
import shutil
import tempfile
from pathlib import Path

from selenium import webdriver
from selenium.webdriver.common.by import By
from selenium.webdriver.support.ui import WebDriverWait


def viewport(browser, width, height):
    browser.execute_cdp_cmd("Emulation.setDeviceMetricsOverride", {
        "width": width, "height": height, "deviceScaleFactor": 1, "mobile": False
    })
    assert browser.execute_script("return innerWidth") == width


def check_session_pages(browser, output, directory):
    source = Path(__file__).resolve().parents[2] / "web" / "session"
    button_check = "return " + (source.parents[1] / "tests" / "unit" / "button_layout.js").read_text(encoding="utf-8")

    def check_buttons(*widths):
        for size in widths:
            viewport(browser, size, height)
            errors = browser.execute_script(button_check)
            assert not errors, (name, size, errors)
        viewport(browser, width, height)

    fixture = Path(directory) / "session-ui"
    fixture.mkdir()
    for asset in ["player.js","media-timeline.js","waveform.js","library.css","library.js","manrope-latin.woff2","manrope-cyrillic.woff2","hutr.svg", "session.css", "session.js", "diagnostics.css", "diagnostics.js"]:
        shutil.copyfile(source / asset, fixture / asset)
    shutil.copyfile(source.parent / "clean-links.js", fixture / "clean-links.js")
    sample = '{"links":{"keys":["utm_source","gclid"],"exceptions":[],"protected":["sig"]},"profile":"Рабочая почта","provider":"DuckDuckGo","template":"https://example.org/?q={searchTerms}"}'
    runtime = """<script>
    const config = """ + sample + """;
    const provider = {name: config.provider, search_url: config.template, is_default: true};
    chrome.runtime = {
      getURL: () => 'data:application/json,' + encodeURIComponent(JSON.stringify(config)),
      getManifest: () => ({chrome_settings_overrides: {search_provider: provider}})
    };
    </script>"""
    for name in ["start", "popup", "diagnostics"]:
        page = fixture / (name + ".html")
        html = (source / page.name).read_text(encoding="utf-8")
        page.write_text(html.replace("</head>", runtime + "</head>"), encoding="utf-8")
        width, height = (360, 560) if name == "popup" else (1380, 850)
        viewport(browser, width, height)
        browser.get(page.as_uri())
        assert browser.find_element(By.CSS_SELECTOR, "img.mark").get_property("naturalWidth") > 0
        WebDriverWait(browser, 5).until(lambda d: d.find_element(By.ID, "profile").text == "Рабочая почта")
        if name == "diagnostics":
            wait = WebDriverWait(browser, 5)
            wait.until(lambda d: len(d.find_elements(By.CSS_SELECTOR, ".pass")) == 7)
            assert browser.find_element(By.ID, "clean-url").text == "https://example.org/?page=2"
            browser.execute_script("document.getElementById('sample-url').value='https://example.org/?sig=a&gclid=b'")
            browser.find_element(By.ID, "test-link").click()
            assert "без изменений" in browser.find_element(By.ID, "clean-url").text
            browser.execute_script("""
              const canvas = document.createElement('canvas');
              canvas.width=320; canvas.height=180;
              const ctx=canvas.getContext('2d');
              window.testFrame=setInterval(()=>ctx.fillRect(0,0,320,180),40);
              const audio=new AudioContext(), oscillator=audio.createOscillator();
              const destination=audio.createMediaStreamDestination();
              oscillator.connect(destination); oscillator.start();
              window.testStreams = [canvas.captureStream(25), destination.stream];
              Object.defineProperty(navigator,'mediaDevices',{value:{
                getUserMedia: async opts => {await audio.resume(); return testStreams[opts.video ? 0 : 1];}
              }});
            """)
            for kind in ["video", "audio"]:
                browser.find_element(By.ID, "check-" + kind).click()
                wait.until(lambda d: "Включено" in d.find_element(By.ID, kind + "-state").text)
            wait.until(lambda d: d.execute_script("return document.getElementById('level').value > -3"))
            wait.until(lambda d: "кадр/с" in d.find_element(By.ID, "video-rate").text)
            assert browser.execute_script("return document.getElementById('camera').videoWidth") == 320
            for kind in ["video", "audio"]:
                browser.find_element(By.ID, "check-" + kind).click()
            assert browser.execute_script("clearInterval(testFrame); return testStreams.every(s => !s.active)")
            browser.execute_script("navigator.mediaDevices.getUserMedia = async () => {throw new DOMException('','NotAllowedError')}")
            browser.find_element(By.ID, "check-video").click()
            wait.until(lambda d: d.find_element(By.ID,"video-settings").is_displayed())
            assert "Рабочая почта" not in browser.find_element(By.ID, "log").text
            browser.find_element(By.ID, "clear").click()
            assert not browser.find_element(By.ID, "log").get_attribute("textContent")
            browser.find_element(By.ID, "run").click()
            wait.until(lambda d: "7 из 7" in d.find_element(By.ID, "log").text)
            assert browser.execute_script("return !Object.keys(localStorage).some(k => k.startsWith('hutr-check-'))")
            assert browser.execute_script("return !Object.keys(sessionStorage).some(k => k.startsWith('hutr-check-'))")
            assert browser.execute_async_script("""
                const done = arguments[0];
                indexedDB.databases().then(dbs => done(!dbs.some(db => db.name.startsWith('hutr-check-'))));
            """)
            browser.execute_script("provider.is_default = false")
            browser.find_element(By.ID, "run").click()
            wait.until(lambda d: "6 из 7" in d.find_element(By.ID, "summary").text)
            assert "Поисковик" in browser.find_element(By.CSS_SELECTOR, "li:has(.fail)").text
            browser.find_element(By.ID, "save").click()
            report = Path(directory) / "hutr-diagnostics.json"
            wait.until(lambda d: report.is_file() and report.stat().st_size)
            raw = report.read_text(encoding="utf-8")
            assert all(value not in raw for value in ["Рабочая почта", "example.org", "DuckDuckGo"])
            checks = json.loads(raw)["checks"]
            assert len(checks) == 7 and [c["label"] for c in checks if not c["ok"]] == ["Поисковик"]
            browser.execute_script("provider.is_default = true")
            browser.find_element(By.ID, "run").click()
            wait.until(lambda d: "7 из 7" in d.find_element(By.ID, "summary").text)
            viewport(browser, 390, 844)
            assert browser.execute_script("return document.documentElement.scrollWidth <= innerWidth")
            check_buttons(320, 390, 850, 1024)
            viewport(browser, 1380, 980)
        else:
            assert "DuckDuckGo" in browser.find_element(By.ID, "provider").text
            assert not browser.find_element(By.ID, "error").is_displayed()
            assert browser.find_element(By.CSS_SELECTOR, "a.diagnose").get_attribute("href") == (fixture / "diagnostics.html").as_uri()
            if name == "popup":
                assert not browser.find_element(By.ID,"player-pane").is_displayed()
                browser.find_element(By.CSS_SELECTOR, "summary").click()
                check_buttons(320, 340, 360)
                browser.find_element(By.CSS_SELECTOR, "summary").click()
                if output: browser.save_screenshot(str(output / "profile-menu.png"))
                browser.find_element(By.ID,"player-tab").click()
            links = browser.find_elements(By.CSS_SELECTOR, 'a[href="media.html"]')
            assert (len(links) == 1 and links[0].is_displayed()) if name == "popup" else not links
            if name == "start":
                assert browser.find_element(By.CSS_SELECTOR, "#search button").is_enabled()
                assert browser.execute_async_script("const done=arguments[0];document.fonts.load('520 18px Manrope','Привет Hutr').then(f=>done(f.length===2))")
                assert browser.execute_script("return getComputedStyle(document.getElementById('query')).fontSize") == "18px"
                for size in (320, 390, 600, 820):
                    viewport(browser, size, height)
                    assert browser.execute_script("return document.documentElement.scrollWidth <= innerWidth")
                viewport(browser, width, height)
            else:
                assert len(browser.find_elements(By.CSS_SELECTOR, ".commands button")) == 5
                assert len(browser.find_elements(By.CSS_SELECTOR, "[data-file]")) == 2
                import wave
                import math
                from array import array
                wav = Path(directory) / "sample.wav"
                with wave.open(str(wav), "wb") as file:
                    file.setparams((1, 2, 8000, 0, "NONE", "NONE"))
                    file.writeframes(array("h", (
                        round(12000 * math.sin(i / 5) * math.cos(i / 5240) * (0.6 + 0.4 * math.sin(i / 818)))
                        for i in range(128000)
                    )).tobytes())
                browser.find_element(By.ID,"audio-file").send_keys(str(wav))
                WebDriverWait(browser,5).until(lambda d: d.execute_script("return document.getElementById('audio-player').readyState >= 2"))
                assert browser.find_element(By.ID,"play").is_enabled()
                slider = browser.find_element(By.CSS_SELECTOR, ".waveform input")
                WebDriverWait(browser,5).until(lambda d: slider.get_property("max") == "16")
                browser.find_element(By.ID, "play").click()
                assert browser.find_element(By.ID, "audio-player").get_property("paused")
                from selenium.webdriver.common.action_chains import ActionChains
                offset = round(slider.rect["width"] / 5)
                ActionChains(browser).move_to_element(slider).click_and_hold().move_by_offset(-offset,0).release().perform()
                audio = browser.find_element(By.ID, "audio-player")
                at = audio.get_property("currentTime")
                assert abs(at - 4.8) < 0.12, at
                browser.find_element(By.ID, "forward").click()
                assert abs(audio.get_property("currentTime") - at - 5) < 0.02
                browser.find_element(By.ID, "backward").click()
                assert abs(audio.get_property("currentTime") - at) < 0.02
                assert audio.get_property("paused")
                assert abs(float(slider.get_property("value")) - at) < 0.01
                assert browser.find_element(By.ID, "volume").get_attribute("aria-valuetext") == "70%"
                read_wave = """
                    const canvas = document.querySelector('.waveform canvas');
                    const ctx = canvas.getContext('2d');
                    const pixels = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
                    return [0.1, 0.4, 0.85].map(start => {
                        let alpha = 0;
                        const y = Math.round(canvas.height * 0.69) - 1;
                        for (let x = Math.floor(start * canvas.width); x < (start + 0.08) * canvas.width; x++) {
                            alpha = Math.max(alpha, pixels[4 * (y * canvas.width + x) + 3]);
                        }
                        return alpha;
                    });
                """
                WebDriverWait(browser, 5).until(lambda d: not audio.get_property("seeking"))
                paused_at = audio.get_property("currentTime")
                before = browser.execute_script(read_wave)
                ActionChains(browser).move_to_element_with_offset(slider, offset, 0).perform()
                after = browser.execute_script(read_wave)
                assert after[0] == before[0] and after[2] == before[2]
                assert after[0] > after[1] > before[1] > 0, (before, after)
                assert audio.get_property("currentTime") == paused_at
                if output:
                    browser.find_element(By.ID, "player-pane").screenshot(str(output / "player-hover.png"))
                ActionChains(browser).move_to_element(browser.find_element(By.ID, "repeat")).perform()
                assert browser.execute_script(read_wave) == before
                browser.find_element(By.ID,"repeat").click()
                assert browser.find_element(By.ID,"audio-player").get_property("loop")
                assert browser.find_element(By.ID,"file-name").text == "sample.wav"
                check_buttons(320, 340, 360)
                for theme in ("light", "dark"):
                    browser.execute_cdp_cmd("Emulation.setEmulatedMedia", {
                        "features": [{"name": "prefers-color-scheme", "value": theme}]
                    })
                    viewport(browser, 320, height)
                    assert not browser.execute_script(button_check)
                    assert browser.execute_script("""
                        const box = document.querySelector('.waveform');
                        return box.clientWidth > 150 && document.body.scrollHeight <= 598 &&
                          document.getElementById('file-name').clientWidth > 80 &&
                          document.querySelector('.full-player').title.includes('полном плеере');
                    """)
                    if output:
                        browser.find_element(By.ID, "player-pane").screenshot(str(output / f"player-{theme}.png"))
                viewport(browser, width, height)
                browser.execute_cdp_cmd("Emulation.setEmulatedMedia", {"features": []})
                browser.find_element(By.ID,"profile-tab").click()
                browser.find_element(By.ID,"player-tab").click()
                assert browser.find_element(By.ID,"file-name").text == "sample.wav"
                assert browser.execute_script("return document.documentElement.scrollWidth <= innerWidth")
        if output:
            assert browser.save_screenshot(str(output / (name + ".png")))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--browser", type=Path, required=True)
    parser.add_argument("--screenshots", type=Path)
    args = parser.parse_args()
    if args.screenshots:
        args.screenshots.mkdir(parents=True, exist_ok=True)
    options = webdriver.ChromeOptions()
    options.binary_location = str(args.browser.resolve(strict=True))
    options.add_argument("--headless")
    options.add_argument("--remote-debugging-pipe")
    options.add_argument("--no-first-run")
    options.add_argument("--disable-background-networking")
    with tempfile.TemporaryDirectory() as data, webdriver.Chrome(options=options) as browser:
        browser.execute_cdp_cmd("Browser.setDownloadBehavior", {"behavior": "allow", "downloadPath": data})
        check_session_pages(browser, args.screenshots, data)
        errors = [entry for entry in browser.get_log("browser") if entry["level"] == "SEVERE"]
        assert not errors, errors
    print("Session start page, popup and diagnostics passed")


if __name__ == "__main__":
    main()
