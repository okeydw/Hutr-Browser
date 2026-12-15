from selenium.webdriver.common.by import By


CASES = [
    ('<a href="#one">Купить <span style="opacity:0">скрыто</span> билет</a>', "Купить билет"),
    ('<a href="#two">Купить <b>билет</b> завтра</a>', "Купить билет завтра"),
    ('<a href="#three" hidden>Купить билет</a>', ""),
    ('<div style="display:contents">Hello <b style="opacity:0">none</b> world</div>', "Hello world"),
    ("<table><tr><th>One</th><th>Two</th></tr><tr><td>A</td><td>B</td></tr></table>", "One Two\nA B"),
    ("<p>A&nbsp;&nbsp;B&#x200B;C&#x200e;D &#x2066; E</p>", "A  BCD \u2066 E"),
    ("<p>Line<br><br>Another</p>", "Line\n\nAnother"),
    ("<div>Before<p>One</p><p>Two</p>After</div>", "Before\nOne\nTwo\nAfter"),
    ('<div style="white-space:pre">   Hello     World   </div>', "   Hello     World   "),
    ('<div style="visibility:hidden">Hide <b style="visibility:visible">Show</b></div>', "Show"),
    ('<div style="text-transform:uppercase">Мир <span>друг</span></div>', "МИР ДРУГ"),
    ('<div style="height:0;overflow:hidden">Zero</div>', ""),
    ('<div style="display:none">Hidden</div>', ""),
    ("<select><option>First</option><option>Second</option></select>", "First\nSecond"),
    ('<a> Text <span style="display:none">Closed</span> <b>next</b></a>', "Text next"),
    ("<div><span>Alpha &nbsp; </span> <span> Beta</span></div>", "Alpha   Beta"),
    ('<div style="white-space:pre-line"> A   B\n C   D </div>', "A B\n C D"),
    ('<div>Before <input value="ok"> After</div>', "Before After"),
    ('<div>A <span style="display:inline-block">B</span> C</div>', "A B C"),
    ('<div style="display:flex"><span>First</span><span>Second</span></div>', "First\nSecond"),
    ('<div>One <span style="visibility:hidden">2</span> Three</div>', "One Three"),
    ('<div>Left<span style="opacity:0">Hidden</span>Right</div>', "LeftRight"),
    ('<div>Inline <span style="white-space:pre">   pre    </span> End</div>', "Inline    pre     End"),
    ("<div>Head<br>  <br><br> Tail <br></div>", "Head\n\n\nTail"),
    ("<div><p>First</p><p></p><p>Next</p></div>", "First\nNext"),
    ('<div style="white-space:pre-wrap">  A     B\n    C </div>', "  A     B\n    C "),
    ('<p style="white-space:pre-line"> A   B   \n   C     D   </p>', "A B \n C D"),
    ("<div><span>Alpha</span><span>Beta</span></div>", "AlphaBeta"),
    ('<div>   A <div style="display:inline-block"> B </div>C </div>', "A B C"),
    ('<div> Before <img alt="Logo"> After</div>', "Before After"),
    ('<div>A <svg><title>Title</title><text x="0" y="12">svg</text></svg> B</div>', "A Title\nsvg\nB"),
    ('<div style="opacity:0">Hidden<button>Test</button></div>', ""),
    ('<div>Text <span style="text-transform:capitalize">hello world-foo</span> and more</div>',
     "Text Hello World-Foo and more"),
    ("<div><textarea>  One\n  Two </textarea></div>", "  One\n  Two "),
    ('<div>A <span style="display:contents">content</span> B</div>', "A\ncontent\nB"),
    ('<div style="display:contents">content</div>', "content"),
    ('<a>AB<span style="display:contents">C</span>DE</a>', "AB\nC\nDE"),
    ("<table><tr><td>First <b>One</b></td><td> Second  </td></tr></table>", "First One Second"),
    ('<div style="display:none"><select><option>Hidden</option></select></div>', ""),
    ("<div><p>A<br><br></p><p> B </p></div>", "A\n\nB"),
    ('<div style="text-transform:uppercase">abc   &nbsp; de</div>', "ABC   DE"),
    ('<div style="visibility:hidden">Hidden <i style="visibility:visible">Visible</i> Hidden</div>', "Visible"),
    ('<div><span style="user-select:none">copy</span> <input type=button value=Click></div>', "copy"),
    ('<a style="opacity:0">Hidden link</a>', ""),
    ('<div id="component"><span slot="txt">Slotted</span></div>', "Shadow Slotted content"),
]


def verify(driver, origin):
    driver.get(origin + "/tab")
    nodes = driver.execute_script("""
        document.body.innerHTML = arguments[0];
        const host = document.querySelector('#component');
        host.attachShadow({mode:'open'}).innerHTML =
            '<a href="#inside">Shadow <slot name="txt">Fallback</slot> content</a>';
        return [...document.body.children];
    """, "".join(html for html, _ in CASES))
    assert len(nodes) == len(CASES)
    for node, (html, expected) in zip(nodes, CASES):
        actual = node.text
        assert actual == expected, (html, actual, expected)
    assert driver.find_elements(By.LINK_TEXT, "Купить билет") == nodes[:1]
    assert driver.find_elements(By.PARTIAL_LINK_TEXT, "билет") == nodes[:2]
    assert not driver.find_elements(By.PARTIAL_LINK_TEXT, "скрыто")
    assert not driver.find_elements(By.LINK_TEXT, "Hidden link")
    assert nodes[-1].shadow_root.find_element(By.CSS_SELECTOR, "a").text == "Shadow Slotted content"
    driver.execute_script("arguments[0].firstElementChild.remove()", nodes[-1])
    assert nodes[-1].text == "Shadow Fallback content"
    driver.execute_script("arguments[0].firstElementChild.style.opacity = '1'", nodes[0])
    assert not driver.find_elements(By.LINK_TEXT, "Купить билет")
    assert driver.find_element(By.LINK_TEXT, "Купить скрыто билет") == nodes[0]
    print(f"Rendered text passed for {len(nodes)} fixtures, updated links and Shadow DOM slot changes")
