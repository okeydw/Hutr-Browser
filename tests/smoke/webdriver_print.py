import base64
import re

from selenium.common.exceptions import InvalidArgumentException, NoSuchWindowException
from selenium.webdriver.common.print_page_options import PrintOptions
from selenium.webdriver.remote.command import Command


PAGES = {
    "/print": """<!doctype html><title>Quarterly report</title>
        <style>section { break-before:page; background:#478cab }</style>
        First<iframe srcdoc="<title>Frame</title>Child"></iframe>
        <section>Second</section><section>Third</section>""",
    "/print-small": """<!doctype html><style>@page {size:4in 6in}</style>One page""",
}


def check_pdf(encoded, pages, width, height):
    data = base64.b64decode(encoded, validate=True)
    assert data.startswith(b"%PDF-") and data.rstrip().endswith(b"%%EOF")
    assert len(re.findall(rb"/Type\s*/Page\b", data)) == pages
    boxes = re.findall(rb"/MediaBox\s*\[([^\]]+)\]", data)
    assert boxes
    for box in boxes:
        x, y, w, h = map(float, box.split())
        assert x == y == 0 and abs(w - width) < 2 and abs(h - height) < 2, box


def verify_print(driver, origin):
    driver.get(origin + "/print")
    home = driver.current_window_handle
    driver.switch_to.frame(0)
    check_pdf(driver.print_page(), 3, 612, 792)
    assert driver.execute_script("return document.title") == "Frame"
    driver.switch_to.default_content()
    options = PrintOptions()
    options.set_page_size(PrintOptions.A4)
    options.orientation = "landscape"
    options.background = True
    options.margin_left = 1.5
    options.scale = 0.9
    options.page_ranges = ["-1", "3-"]
    check_pdf(driver.print_page(options), 2, 842, 595)
    for invalid in [{"scale": 0}, {"pageRanges": ["3-2"]}, {"pageRanges": ["99"]},
                    {"margin": {"bottom": 90}}, {"page": None}, {"background": "false"}]:
        try:
            driver.execute(Command.PRINT_PAGE, invalid)
        except InvalidArgumentException:
            pass
        else:
            raise AssertionError(invalid)
    driver.switch_to.new_window("tab")
    driver.get(origin + "/print-small")
    options = PrintOptions()
    options.shrink_to_fit = False
    check_pdf(driver.print_page(options), 1, 288, 432)
    driver.close()
    try:
        driver.print_page()
    except NoSuchWindowException:
        pass
    else:
        raise AssertionError("Printed after closing selected tab")
    driver.switch_to.window(home)
    check_pdf(driver.execute(Command.PRINT_PAGE, {"pageRanges": [2]})["value"], 1, 612, 792)
    driver.execute_script("""
        const canvas = document.createElement('canvas');
        canvas.width = canvas.height = 512;
        const ctx = canvas.getContext('2d');
        const image = ctx.createImageData(512, 512);
        let seed = 41;
        for (let i = 0; i < image.data.length; i++) {
            seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
            image.data[i] = i % 4 === 3 ? 255 : seed >>> 24;
        }
        ctx.putImageData(image, 0, 0);
        document.querySelector('section').append(canvas);
    """)
    first = driver.execute(Command.PRINT_PAGE, {"pageRanges": [1]})["value"]
    second = driver.execute(Command.PRINT_PAGE, {"pageRanges": [2]})["value"]
    check_pdf(second, 1, 612, 792)
    assert len(second) > len(first) + 262144
    print("Print to PDF, page ranges, sizes, frames and selected tab passed")
