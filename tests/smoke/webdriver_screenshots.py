import base64
import struct
import tempfile
import zlib
from pathlib import Path

from selenium.common.exceptions import ElementClickInterceptedException, StaleElementReferenceException, WebDriverException
from selenium.webdriver.common.by import By


PAGES = {
    "/frame-plane": """<!doctype html>
        <style>
        body { margin: 0 }
        #plane { position:absolute; left:100px; top:60px; transform-origin:0 0; transform:translate(10px,8px) scale(1.5,1.25) }
        iframe { display:block; border:6px solid navy; padding:2px; width:240px; height:160px }
        #cover { position:fixed; inset:0; background:#fff }
        </style>
        <div id="plane"><iframe src="/frame-middle"></iframe></div>
        <div hidden id="cover"></div>""",
    "/frame-middle": """<!doctype html><body style="margin:0">
        <iframe src="/frame-target" style="display:block;position:absolute;left:16px;top:8px;
            box-sizing:border-box;border:4px solid orange;padding:4px;width:200px;height:120px;
            transform:translate(4px,8px)"></iframe>""",
    "/frame-target": """<!doctype html><body style="margin:0">
        <button id="sample" style="position:absolute;left:20px;top:16px;width:64px;height:32px;
            border:0;padding:0;background:#137a43"></button>
        <script>window.hits=[]; document.querySelector('button').onclick=e=>hits.push([e.offsetX,e.offsetY]);</script>""",
    "/captures": """<!doctype html>
        <style>
        body { margin: 0; background: white }
        #sample { width: 83px; height: 47px; margin: 1800px 0 0 40px; background: #2e7af4 }
        #host { display: block; margin: 30px }
        iframe { display: block; margin: 36px; border: 5px solid red; padding: 3px; width: 240px; height: 160px }
        </style>
        <div id="sample"></div>
        <div id="host"></div>
        <iframe src="/capture-child"></iframe>
        <div id="empty" hidden></div>
        <div id="fixed" hidden style="position:fixed;top:21px;left:-18px;width:50px;height:34px;background:#a503ad"></div>
        <script>
        document.querySelector('#host').attachShadow({mode:'open'}).innerHTML =
            '<div style="width:63px;height:29px;background:#d51549"></div>';
        </script>""",
    "/capture-child": """<!doctype html><body style="margin:0;background:#777">
        <iframe src="/capture-inner" style="margin:10px;border:2px solid cyan;width:180px;height:105px"></iframe>""",
    "/capture-inner": """<!doctype html><body style="margin:0;background:#eee">
        <div id="inner" style="margin:480px 0 0 23px;width:71px;height:27px;background:#137a43"></div>""",
}


def check_png(data, width, height, rgb, ratio):
    assert data.startswith(b"\x89PNG\r\n\x1a\n")
    w, h, depth, kind = struct.unpack_from(">IIBB", data, 16)
    assert abs(w - width * ratio) <= 1 and abs(h - height * ratio) <= 1, (w, h, width, height, ratio)
    assert depth == 8 and kind in (2, 6), (depth, kind)
    offset = 8
    compressed = bytearray()
    while offset < len(data):
        size, chunk = struct.unpack_from(">I4s", data, offset)
        if chunk == b"IDAT":
            compressed.extend(data[offset + 8:offset + 8 + size])
        offset += size + 12
    raw = zlib.decompress(compressed)
    assert raw[0] in range(5)
    assert raw[1:4].hex() == rgb, (raw[1:4].hex(), rgb)


def verify_captures(driver, origin):
    driver.get(origin + "/captures")
    ratio = driver.execute_script("return devicePixelRatio")
    sample = driver.find_element(By.ID, "sample")
    assert driver.execute_script("return scrollY") == 0
    check_png(sample.screenshot_as_png, 83, 47, "2e7af4", ratio)
    assert driver.execute_script("return scrollY") > 0
    driver.execute_script("arguments[0].remove()", sample)
    try:
        _ = sample.screenshot_as_png
    except StaleElementReferenceException:
        pass
    else:
        raise AssertionError("A removed element was captured")
    shadow = driver.find_element(By.ID, "host").shadow_root.find_element(By.CSS_SELECTOR, "div")
    check_png(base64.b64decode(shadow.screenshot_as_base64, validate=True), 63, 29, "d51549", ratio)
    if "hutr:runtime" in driver.capabilities:
        fixed = driver.find_element(By.ID, "fixed")
        driver.execute_script("""
            const rect = arguments[1].getBoundingClientRect();
            const fixed = arguments[0];
            fixed.hidden = false;
            fixed.style.left = rect.left + 'px';
            fixed.style.top = rect.top + 'px';
        """, fixed, shadow)
        check_png(shadow.screenshot_as_png, 63, 29, "a503ad", ratio)
        driver.execute_script("Object.assign(arguments[0].style, {left: '-18px', top: '21px'})", fixed)
        with tempfile.TemporaryDirectory() as output:
            path = Path(output) / "fixed.png"
            assert fixed.screenshot(str(path))
            check_png(path.read_bytes(), 32, 34, "a503ad", ratio)
        driver.execute_script("arguments[0].remove()", fixed)
        try:
            _ = driver.find_element(By.ID, "empty").screenshot_as_png
        except WebDriverException as error:
            assert "видимой области" in error.msg, error
        else:
            raise AssertionError("Empty rectangle was captured")
    driver.switch_to.frame(0)
    driver.switch_to.frame(0)
    try:
        inner = driver.find_element(By.ID, "inner")
        check_png(inner.screenshot_as_png, 71, 27, "137a43", ratio)
    finally:
        driver.switch_to.default_content()
    print("Element PNG dimensions and pixels, scrolling, shadow root, nested frames and stale elements passed")


def verify_frame_transforms(driver, origin):
    driver.get(origin + "/frame-plane")
    ratio = driver.execute_script("return devicePixelRatio")
    driver.switch_to.frame(0)
    driver.switch_to.frame(0)
    try:
        sample = driver.find_element(By.ID, "sample")

        def verify_center(expected):
            sample.click()
            hits = driver.execute_script("return hits")
            assert len(hits) == expected, hits
            x, y = hits[-1]
            assert abs(x - 32) <= 1 and abs(y - 16) <= 1, hits

        verify_center(1)
        check_png(sample.screenshot_as_png, 96, 40, "137a43", ratio)
        driver.execute_script("top.document.getElementById('cover').hidden=false")
        try:
            sample.click()
        except ElementClickInterceptedException:
            pass
        else:
            raise AssertionError("Overlay did not intercept transformed click")
        driver.execute_script("""
            top.document.getElementById('cover').hidden=true;
            const plane=top.document.getElementById('plane');
            plane.style.transform='translate(200px,0) rotate(90deg)';
        """)
        verify_center(2)
        check_png(sample.screenshot_as_png, 32, 64, "137a43", ratio)
        driver.execute_script("Object.assign(arguments[0].style, {position:'fixed',left:'-16px'})", sample)
        check_png(sample.screenshot_as_png, 32, 48, "137a43", ratio)
        driver.execute_script("Object.assign(arguments[0].style, {position:'absolute',left:'20px'})", sample)
        driver.execute_script("""
            const plane=top.document.getElementById('plane');
            plane.style.transform='none';
            plane.style.scale='-1 1';
            plane.style.translate='280px 0';
            frameElement.style.transform='scale(0.75)';
        """)
        verify_center(3)
        check_png(sample.screenshot_as_png, 48, 24, "137a43", ratio)
        driver.execute_script("""
            const plane=top.document.getElementById('plane');
            plane.style.scale='none';
            plane.style.translate='none';
            plane.style.rotate='12deg';
            frameElement.style.transform='skewX(14deg)';
        """)
        verify_center(4)
        driver.execute_script("""
            const plane=top.document.getElementById('plane');
            plane.style.rotate='none';
            plane.style.zoom='1.25';
            frameElement.style.transform='none';
        """)
        verify_center(5)
        zoomed = sample.screenshot_as_png
        check_png(zoomed, 80, 40, "137a43", ratio)
        if ratio == 1:
            assert struct.unpack_from(">II", zoomed, 16) == (80, 40)
        driver.execute_script("""
            const plane=top.document.getElementById('plane');
            plane.style.zoom='1';
            plane.style.transform='rotate(30deg)';
            frameElement.style.transformOrigin='0 0';
            frameElement.style.transform='rotate(-30deg)';
        """)
        verify_center(6)
        unrotated = sample.screenshot_as_png
        w, h = struct.unpack_from(">II", unrotated, 16)
        assert abs(w - 64 * ratio) <= 1 and abs(h - 32 * ratio) <= 1, (w, h)
        driver.execute_script("""
            top.document.getElementById('plane').style.transform='none';
            frameElement.style.transform='perspective(300px) rotateY(25deg)';
        """)
        for action in (sample.click, lambda: sample.screenshot_as_png):
            try:
                action()
            except WebDriverException as error:
                assert "3D" in error.msg, error
            else:
                raise AssertionError("Unsupported 3D geometry accepted")
        assert driver.execute_script("return hits.length") == 6
    finally:
        driver.switch_to.default_content()
    print("Nested transformed frames, click coordinates, overlays, PNG crops and 3D rejection passed")
