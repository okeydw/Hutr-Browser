import time

from selenium.common.exceptions import InvalidArgumentException, MoveTargetOutOfBoundsException, StaleElementReferenceException
from selenium.webdriver.common.action_chains import ActionChains
from selenium.webdriver.common.actions.wheel_input import ScrollOrigin
from selenium.webdriver.common.by import By
from selenium.webdriver.common.keys import Keys
from selenium.webdriver.remote.command import Command
from selenium.webdriver.support.ui import WebDriverWait


FIXTURE = """
document.body.innerHTML = `
<style>
body { margin:0; height:1800px; user-select:none }
button, input, #drag, #target, #pane, iframe { position:absolute; box-sizing:border-box; width:100px; height:54px }
button { top:30px; left:40px } input { top:30px; left:180px }
#drag { top:130px; left:50px; background:navy }
#target { top:130px; left:260px; background:orange }
#pane { top:210px; left:50px; height:100px; overflow:auto }
iframe { top:220px; left:220px; width:200px; height:130px; border:0 }
#last { top:1530px }
</style>
<button id="first">Hover</button><input id="text">
<div id="drag"></div><div id="target"></div>
<div id="pane"><div style="height:600px">Scrollable</div></div>
<iframe></iframe><button id="last">End</button>`;
window.signals=[];
const on = (el, type, fn) => el.addEventListener(type, fn);
const first = document.querySelector('#first');
on(first,'mouseenter',()=>signals.push('hover'));
on(first,'dblclick',e=>signals.push('twice:'+e.detail));
on(first,'click',e=>signals.push(e.shiftKey?'shift':'click'));
on(first,'contextmenu',e=>{e.preventDefault();signals.push('context')});
on(document.querySelector('#drag'),'mousedown',()=>signals.push('down'));
on(document.querySelector('#target'),'mousemove',e=>{if(e.buttons===1)signals.push('drag')});
on(document.querySelector('#target'),'mouseup',()=>signals.push('up'));
on(document,'mouseup',()=>signals.push('released:mouse'));
on(document.querySelector('#last'),'click',()=>signals.push('end'));
on(document,'keyup',e=>signals.push('released:'+e.key));
const inner=document.querySelector('iframe').contentDocument;
inner.body.innerHTML='<button style="margin:12px;padding:8px">Child</button>';
on(inner.querySelector('button'),'click',()=>signals.push('frame'));
"""


def verify_actions(driver, origin):
    driver.get(origin + "/tab")
    driver.execute_script(FIXTURE)
    find = lambda key: driver.find_element(By.ID, key)
    chain = lambda: ActionChains(driver, duration=60)
    events = lambda: driver.execute_script("return window.signals")
    first = find("first")
    chain().move_to_element_with_offset(first, 8, 3).perform()
    assert "hover" in events()
    chain().double_click(first).perform()
    assert "twice:2" in events(), events()
    chain().context_click(first).perform()
    assert "context" in events()
    chain().key_down(Keys.SHIFT).click(first).key_up(Keys.SHIFT).perform()
    assert "shift" in events()
    field = find("text")
    chain().click(field).key_down(Keys.SHIFT).send_keys("ab").key_up(Keys.SHIFT).send_keys("c").perform()
    assert field.get_property("value") == "ABc"
    chain().key_down(Keys.SHIFT).perform()
    chain().send_keys("d").perform()
    chain().reset_actions()
    chain().send_keys("e").perform()
    assert field.get_property("value") == "ABcDe"
    assert "released:Shift" in events()
    chain().drag_and_drop(find("drag"), find("target")).perform()
    signals = events()
    assert signals.index("down") < signals.index("drag") < signals.index("up"), signals
    before = events().count("released:mouse")
    chain().click_and_hold(find("drag")).move_by_offset(210, 0).perform()
    chain().reset_actions()
    assert events().count("released:mouse") == before + 1, events()
    driver.execute_script("""
        const source=document.querySelector('#drag'), target=document.querySelector('#target');
        source.draggable=true;
        source.ondragstart=e=>e.dataTransfer.setData('text/plain','card-72');
        target.ondragover=e=>e.preventDefault();
        target.ondrop=e=>{e.preventDefault(); signals.push('drop:'+e.dataTransfer.getData('text/plain'))};
    """)
    chain().click_and_hold(find("drag")).move_by_offset(24, 0).move_to_element(find("target")).move_by_offset(2, 0).pause(0.1).release().perform()
    WebDriverWait(driver, 2).until(lambda _: "drop:card-72" in events())
    pane = find("pane")
    chain().scroll_from_origin(ScrollOrigin.from_element(pane), 0, 115).perform()
    WebDriverWait(driver, 3).until(lambda _: pane.get_property("scrollTop") > 0)
    driver.switch_to.frame(0)
    child = driver.find_element(By.TAG_NAME, "button")
    chain().move_to_element(child).click().perform()
    driver.switch_to.default_content()
    assert "frame" in events()
    chain().scroll_to_element(find("last")).click(find("last")).perform()
    assert "end" in events()
    driver.execute_script("arguments[0].remove()", first)
    for exc, run in [
        (StaleElementReferenceException, lambda: chain().move_to_element(first).perform()),
        (MoveTargetOutOfBoundsException, lambda: chain().move_by_offset(-10000, 0).perform()),
        (InvalidArgumentException, lambda: driver.execute(Command.W3C_ACTIONS, {"actions": [
            {"type": "pointer", "id": "mouse", "actions": [{"type": "pointerMove", "x": "bad", "y": 2}]}
        ]})),
    ]:
        try:
            run()
        except exc:
            pass
        else:
            raise AssertionError(exc)
    chain().reset_actions()
    chain().click(find("last")).perform()
    assert events().count("end") == 2
    if "hutr:profileId" in driver.capabilities:
        verify_input_state(driver, origin)
    print("Selenium actions: hover, double and context click, modifiers, drag, reset, wheel, iframe and errors passed")


def verify_input_state(driver, origin):
    driver.get(origin + "/tab")
    driver.execute_script(FIXTURE)
    home = driver.current_window_handle
    field = driver.find_element(By.ID, "text")
    ActionChains(driver).click(field).key_down(Keys.SHIFT).perform()
    driver.switch_to.new_window("tab")
    try:
        driver.get(origin + "/tab")
        driver.execute_script(FIXTURE)
        other = driver.find_element(By.ID, "text")
        driver.find_element(By.ID, "first").click()
        assert driver.execute_script("return signals.includes('click') && !signals.includes('shift')")
        ActionChains(driver).click(other).send_keys("x").perform()
        assert other.get_property("value") == "x"
        ActionChains(driver).reset_actions()
    finally:
        driver.close()
        driver.switch_to.window(home)
    driver.find_element(By.ID, "first").click()
    assert driver.execute_script("return signals.includes('shift')")
    field.click()
    ActionChains(driver).send_keys("x").key_up(Keys.SHIFT).perform()
    assert field.get_property("value") == "X"
    try:
        driver.execute(Command.W3C_ACTIONS, {"actions": [
            {"type": "key", "id": "key", "actions": [
                {"type": "keyDown", "value": "a"},
                {"type": "keyUp", "value": "invalid"}
            ]}
        ]})
    except InvalidArgumentException:
        pass
    else:
        raise AssertionError("Invalid keyUp was accepted")
    assert field.get_property("value") == "X"
    try:
        ActionChains(driver).key_down(Keys.SHIFT).move_by_offset(-10000, 0).perform()
    except MoveTargetOutOfBoundsException:
        pass
    else:
        raise AssertionError("Offscreen movement was accepted")
    start = time.monotonic()
    ActionChains(driver).pause(0.12).send_keys("y").perform()
    assert time.monotonic() - start >= 0.11
    assert field.get_property("value") == "Xy"
    field.send_keys("z")
    assert field.get_property("value") == "Xyz"
    ActionChains(driver).reset_actions()
    print("Per-tab key state, validation before dispatch, error cleanup and timed pause passed")
