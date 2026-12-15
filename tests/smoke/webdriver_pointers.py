from selenium.common.exceptions import InvalidArgumentException, MoveTargetOutOfBoundsException
from selenium.webdriver.common.actions.action_builder import ActionBuilder
from selenium.webdriver.common.by import By
from selenium.webdriver.support.ui import WebDriverWait


FIXTURE = """
document.body.innerHTML = `
<style>
body { margin: 0 }
#pad { position:absolute; left:32px; top:40px; width:320px; height:180px; background:#253859; touch-action:none }
iframe { position:absolute; left:50px; top:240px; width:260px; height:90px; border:0 }
</style>
<canvas id="pad" width="320" height="180"></canvas><iframe></iframe>`;
window.events = [];
const pad = document.getElementById('pad');
const ctx = pad.getContext('2d');
for (const type of ['pointerdown','pointermove','pointerup','pointercancel']) {
    pad.addEventListener(type, e => {
        events.push([e.type,e.pointerType,e.pointerId,e.clientX,e.clientY,e.pressure,e.tiltX,e.tiltY,e.twist,e.buttons]);
        if (e.type === 'pointermove' && e.buttons === 1) ctx.fillRect(e.offsetX-3,e.offsetY-3,6,6);
    });
}
window.contacts = [];
for (const type of ['touchstart','touchmove','touchend','touchcancel']) {
    pad.addEventListener(type, e => contacts.push([type, ...Array.from(e.touches, p => p.clientX)]));
}
const inner = document.querySelector('iframe').contentDocument;
inner.body.innerHTML = '<button style="width:160px;height:60px">Inside</button>';
inner.querySelector('button').addEventListener('click', () => window.tapped = true);
"""


def verify(driver, origin):
    driver.get(origin + "/tab")
    driver.execute_script(FIXTURE)
    pad = driver.find_element(By.ID, "pad")
    actions = ActionBuilder(driver)
    actions.clear_actions()
    pen = actions.add_pointer_input("pen", "stylus")
    left = actions.add_pointer_input("touch", "left")
    right = actions.add_pointer_input("touch", "right")
    events = lambda: driver.execute_script("return events")
    contacts = lambda: driver.execute_script("return contacts")
    try:
        pen.create_pointer_move(origin=pad, duration=0)
        pen.create_pointer_down(button=0, pressure=0.25)
        actions.perform()
        pen.create_pointer_move(origin="pointer", x=44, y=18, duration=80, pressure=0.75,
                                tilt_x=20, tilt_y=-12, twist=55)
        pen.create_pointer_up(0)
        actions.perform()
        stroke = [row for row in events() if row[1] == "pen"]
        down = next(row for row in stroke if row[0] == "pointerdown")
        moves = [row for row in stroke if row[0] == "pointermove" and row[-1] == 1]
        assert down[3:6] == [192, 130, 0.25], stroke
        assert moves and moves[-1][3:9] == [236, 148, 0.75, 20, -12, 55], stroke
        assert stroke[-1][0] == "pointerup" and stroke[-1][-1] == 0, stroke
        assert driver.execute_script("return document.querySelector('canvas').getContext('2d').getImageData(204,108,1,1).data[3]") == 255

        for finger, offset in [(left, -34), (right, 34)]:
            finger.create_pointer_move(origin=pad, x=offset, duration=0)
            finger.create_pointer_down(button=0)
        actions.perform()
        assert contacts()[-1] == ["touchstart", 158, 226], contacts()
        left.create_pointer_move(origin="pointer", x=-45, y=0, duration=80)
        right.create_pointer_move(origin="pointer", x=45, y=0, duration=80)
        actions.perform()
        WebDriverWait(driver, 3, poll_frequency=0.05).until(
            lambda d: d.execute_script("return contacts.at(-1)") == ["touchmove", 113, 271],
            "The two touches did not reach their final positions",
        )
        left.create_pointer_up(0)
        actions.perform()
        assert contacts()[-1] == ["touchend", 271], contacts()
        right.create_pointer_move(origin="pointer", x=15, y=0, duration=20)
        right.create_pointer_up(0)
        actions.perform()
        assert contacts()[-2:] == [["touchmove", 286], ["touchend"]], contacts()
        touch = [row for row in events() if row[1] == "touch"]
        assert len({row[2] for row in touch if row[0] == "pointerdown"}) == 2, touch
        assert len([row for row in touch if row[0] == "pointerup"]) == 2, touch

        left.create_pointer_down(button=0)
        left.create_pointer_cancel()
        actions.perform()
        assert contacts()[-1] == ["touchcancel"], contacts()
        left.create_pointer_down(button=0)
        actions.perform()
        actions.clear_actions()
        assert contacts()[-1] == ["touchend"], contacts()
        chord = ActionBuilder(driver)
        for i in range(10):
            finger = chord.add_pointer_input("touch", f"contact-{i}")
            finger.create_pointer_move(origin=pad, x=24 * i - 108, duration=0)
            finger.create_pointer_down(button=0)
        chord.perform()
        assert contacts()[-1] == ["touchstart", *range(84, 301, 24)], contacts()
        chord.clear_actions()
        assert contacts()[-1] == ["touchend"], contacts()
        before = contacts()
        left.create_pointer_move(origin=pad, duration=0)
        left.create_pointer_down(button=0)
        left.create_pointer_move(origin="pointer", x=5, y=0, pressure=1.5)
        try:
            actions.perform()
        except InvalidArgumentException:
            assert contacts() == before
        else:
            raise AssertionError("Invalid pressure accepted")
        left.create_pointer_move(origin=pad, duration=0)
        left.create_pointer_down(button=0)
        left.create_pointer_move(origin="pointer", x=-10000, y=0, duration=0)
        try:
            actions.perform()
        except MoveTargetOutOfBoundsException:
            assert contacts()[-1] == ["touchcancel"], contacts()
        else:
            raise AssertionError("Move outside the page accepted")

        driver.switch_to.frame(0)
        inner = driver.find_element(By.TAG_NAME, "button")
        left.create_pointer_move(origin=inner, duration=0)
        left.create_pointer_down(button=0)
        left.create_pointer_up(0)
        actions.perform()
        driver.switch_to.default_content()
        WebDriverWait(driver, 3).until(lambda d: d.execute_script("return window.tapped"))
    finally:
        driver.switch_to.default_content()
        actions.clear_actions()
    print("Selenium pen stroke, two touches, partial release, reset, cancellation and nested button passed")
