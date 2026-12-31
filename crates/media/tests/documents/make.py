"""Creates the documents in this folder. Needs LibreOffice, python-docx, python-pptx, openpyxl,
reportlab, Pillow, the fonts GNU Unifont and Liberation (OFL-1.1), FreeSerif and Loma (GPL with an
exception for documents), and Chromium, whose path is in the variable CHROMIUM. All contents are
written for this purpose. Names of functions as arguments create only their documents."""

import datetime
import os
import shutil
import subprocess
import sys
import tempfile
import time

import docx
import openpyxl
import pptx
from docx.enum.text import WD_ALIGN_PARAGRAPH
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from PIL import Image, ImageDraw
from reportlab.lib.pdfencrypt import StandardEncryption
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.cidfonts import UnicodeCIDFont
from reportlab.pdfgen import canvas

here = os.path.dirname(os.path.abspath(__file__))
work = tempfile.mkdtemp()
FONT = "Unifont-JP"

LONG = (
    "文件管理器在中文文件名中搜索时，可以输入汉字、全拼或者拼音首字母，"
    "也可以把它们混合在一起。这一段文字很长，在页面上会占用好几行，"
    "因此提取出来的结果必须重新连接成一个完整的段落，中间不能出现多余的空格。"
)
ENGLISH = (
    "The quick brown fox jumps over the lazy dog, and this sentence goes on for long enough "
    "that every program has to continue it on another line of the page, where the words must "
    "still be separated by spaces."
)


def convert(source, *kinds):
    for kind in kinds:
        subprocess.run(
            ["soffice", "--headless", "--convert-to", kind, "--outdir", here, source],
            check=True,
            stdout=subprocess.DEVNULL,
        )


def sign(properties):
    """The templates of the libraries name their authors."""
    for name in ("author", "creator", "last_modified_by", "lastModifiedBy"):
        if hasattr(properties, name):
            setattr(properties, name, "GoodFiles")


def report():
    document = docx.Document()
    style = document.styles["Normal"]
    style.font.name = FONT
    style.element.rPr.rFonts.set(qn("w:eastAsia"), FONT)
    document.sections[0].header.paragraphs[0].text = "页眉文字"
    document.add_paragraph("季度报告")
    document.add_paragraph(LONG)
    document.add_paragraph(ENGLISH)
    link = document.add_paragraph("参见")
    for kind, text in [("begin", None), (None, 'HYPERLINK "https://example.com/hidden"'),
                       ("separate", None), ("", "链接文字"), ("end", None)]:
        run = link.add_run(text if kind == "" else "")
        if kind:
            mark = OxmlElement("w:fldChar")
            mark.set(qn("w:fldCharType"), kind)
            run._r.append(mark)
        elif kind is None:
            code = OxmlElement("w:instrText")
            code.text = text
            run._r.append(code)
    document.add_page_break()
    document.add_paragraph("第二页的标题")
    table = document.add_table(2, 2)
    for cell, text in zip(table._cells, ["名称", "数量", "照片 & 图片", "5 < 6"]):
        cell.text = text
    path = os.path.join(work, "report.docx")
    sign(document.core_properties)
    document.save(path)
    convert(path, "docx", "doc", "odt", "rtf", "pdf", "epub")


def slides():
    show = pptx.Presentation()
    for number, title in enumerate(["封面标题", "第二张幻灯片"], 1):
        slide = show.slides.add_slide(show.slide_layouts[1])
        slide.shapes.title.text = title
        slide.placeholders[1].text = f"要点 {number}.1\n要点 {number}.2"
        box = slide.shapes.add_textbox(0, 0, 3000000, 500000)
        box.text_frame.text = f"文本框 {number}"
        slide.notes_slide.notes_text_frame.text = f"备注 {number}"
    path = os.path.join(work, "slides.pptx")
    sign(show.core_properties)
    show.save(path)
    convert(path, "pptx", "ppt", "odp")


def sheets():
    book = openpyxl.Workbook()
    first = book.active
    first.title = "销售"
    first.append(["城市", "金额", "日期"])
    first.append(["重庆", 12.5, datetime.date(2026, 12, 30)])
    book.create_sheet("空表")
    book.create_sheet("明细").append(["第三张工作表"])
    path = os.path.join(work, "sheets.xlsx")
    sign(book.properties)
    book.save(path)
    convert(path, "xlsx", "xls", "ods")


def small_pdfs():
    page = canvas.Canvas(
        os.path.join(here, "locked.pdf"), encrypt=StandardEncryption("secret", strength=128)
    )
    page.drawString(72, 720, "Needs a password")
    page.save()
    page = canvas.Canvas(os.path.join(here, "layout.pdf"), pagesize=(595, 842))
    page.setFont("Helvetica", 11)
    left = ["Left column starts here and con-", "tinues below without a gap.", "", "Second left para."]
    right = ["Right column is read", "after the left one."]
    for x, lines in [(60, left), (320, right)]:
        for row, line in enumerate(lines):
            page.drawString(x, 760 - row * 14, line)
    # Words placed one by one, without space characters.
    for x, word in [(60, "Placed"), (100, "word"), (130, "by"), (147, "word")]:
        page.drawString(x, 600, word)
    page.showPage()
    # A page that is shown rotated.
    page.setPageRotation(90)
    page.setFont("Helvetica", 11)
    page.saveState()
    page.rotate(90)
    page.drawString(100, -100, "Upright on a rotated page")
    page.drawString(100, -114, "and its second line.")
    page.restoreState()
    page.save()


WRITING = """<!DOCTYPE html><meta charset="utf-8"><title>GoodFiles</title><style>
@page { size: 400px 560px; margin: 30px }
body { font: 16px "Unifont-JP", "Unifont JP"; margin: 0 }
.latin { font-family: "Liberation Sans" }
</style>
<div style="writing-mode: vertical-rl; height: 200px">
<p>竖排的文字从上到下书写，各列从右到左排列，这一段有好几列。</p>
<p>第二段含有 GoodFiles 名称。</p></div>
<p class="latin" style="letter-spacing: .35em">TRACKED HEADING</p>
<p style="text-align-last: justify; width: 300px">分散对齐</p>
<p>ภาษาไทย ที่นี่ น้ำ</p>
<p class="latin" dir="rtl">שלום עולם (12) סוף</p>
<p dir="rtl">مرحبا بالعالم 45 ملفات</p>
<p class="latin">Cafe&#x301; nai&#x308;ve</p>"""


def browse(html, target):
    """Prints a page with Chromium."""
    page = os.path.join(work, "page.html")
    with open(page, "w", encoding="utf-8") as file:
        file.write(html)
    subprocess.run(
        [os.environ["CHROMIUM"], "--headless", "--no-sandbox", "--no-pdf-header-footer",
         f"--print-to-pdf={os.path.join(here, target)}", f"file://{page}"],
        check=True,
        stderr=subprocess.DEVNULL,
    )


def writing():
    """Scripts that run in other directions, as a browser prints them."""
    browse(WRITING, "writing.pdf")


def joined():
    """Marks and letters whose glyphs do not tell their text, which stands beside them. The
    fonts Loma, FreeSerif and Unifont join them in different ways."""
    thai = "ผู้ใช้ ความ น้ำ ที่นี่"
    french, vietnamese = "résumé façade", "tiếng Việt có dấu é"
    rows = [("FreeSerif", thai), ("Unifont", thai), ("Loma", thai),
            ("FreeSerif", french), ("FreeSerif", vietnamese)]
    document = docx.Document()
    for font, text in rows:
        run = document.add_paragraph().add_run(text)
        run.font.name = font
        for script in ("w:cs", "w:eastAsia"):
            run._element.rPr.rFonts.set(qn(script), font)
    path = os.path.join(work, "joined.docx")
    sign(document.core_properties)
    document.save(path)
    convert(path, "pdf")
    rows = [("Loma", thai), ("FreeSerif", thai), ("FreeSerif", f"{french} {vietnamese}")]
    text = "".join(f"<p style='font-family: {font}'>{text}</p>" for font, text in rows)
    browse(f"<!doctype html><meta charset=utf-8><title>GoodFiles</title>{text}", "thai.pdf")


def mixed():
    """Chinese and Latin fonts in one line, as LibreOffice prints them."""
    document = docx.Document()
    style = document.styles["Normal"]
    style.font.name = "Liberation Sans"
    style.element.rPr.rFonts.set(qn("w:eastAsia"), FONT)
    document.add_paragraph("截至 12 月 30 日，GoodFiles 共整理 350 个文件，占 34%。")
    document.add_paragraph("截至12月30日，GoodFiles共整理350个文件。")
    document.add_paragraph().add_run("粗体 Bold 文字").bold = True
    document.add_paragraph("两端分散对齐").alignment = WD_ALIGN_PARAGRAPH.DISTRIBUTE
    table = document.add_table(2, 3)
    texts = ["序号", "名称", "说明", "1", "苹果", "这一格的说明文字很长，需要换行，因此这一行比较高"]
    for cell, text in zip(table._cells, texts):
        cell.text = text
    section = document.add_section()
    direction = OxmlElement("w:textDirection")
    direction.set(qn("w:val"), "tbRl")
    section._sectPr.append(direction)
    document.add_paragraph("竖排的文字从上到下书写，各列从右到左排列。含有 GoodFiles 名称和 12 个数字。")
    path = os.path.join(work, "mixed.docx")
    sign(document.core_properties)
    document.save(path)
    convert(path, "pdf")


def office():
    """Starts LibreOffice for what only its interface offers. Returns the process and its
    desktop."""
    import uno

    pipe = "goodfiles-documents"
    process = subprocess.Popen(
        ["soffice", "--headless", "--norestore", f"--accept=pipe,name={pipe};urp;",
         f"-env:UserInstallation=file://{work}/profile"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    local = uno.getComponentContext()
    create = local.ServiceManager.createInstanceWithContext
    resolver = create("com.sun.star.bridge.UnoUrlResolver", local)
    for _ in range(100):
        try:
            context = resolver.resolve(f"uno:pipe,name={pipe};urp;StarOffice.ComponentContext")
            manager = context.ServiceManager
            desktop = "com.sun.star.frame.Desktop"
            return process, manager.createInstanceWithContext(desktop, context)
        except Exception:
            time.sleep(0.3)
    raise RuntimeError("LibreOffice does not answer")


def value(name, contents):
    from com.sun.star.beans import PropertyValue

    return PropertyValue(Name=name, Value=contents)


def store(document, name, kind, *options):
    target = f"file://{os.path.join(here, name)}"
    document.storeToURL(target, (value("FilterName", kind), *options))


def notes(desktop):
    """A sheet with what stands beside the cells, and with formats that change what they show."""
    from com.sun.star.awt import Point, Rectangle, Size
    from com.sun.star.lang import Locale
    from com.sun.star.table import CellAddress, CellRangeAddress

    book = desktop.loadComponentFromURL("private:factory/scalc", "_blank", 0, ())
    book.DocumentProperties.Author = "GoodFiles"
    sheet = book.Sheets.getByIndex(0)
    sheet.Name = "格式"
    rows = [("百分比", 0.125, "0.0%"), ("编号", 7, "000"), ("时间", 0.375, "HH:MM"),
            ("时长", 1.5, "[HH]:MM:SS"), ("日期时间", 46386.75, "YYYY-MM-DD HH:MM"),
            ("普通", 1234.5, None)]
    for row, (label, number, code) in enumerate(rows):
        sheet.getCellByPosition(0, row).String = label
        cell = sheet.getCellByPosition(1, row)
        cell.Value = number
        if code:
            formats = book.NumberFormats
            key = formats.queryKey(code, Locale("en", "US", ""), False)
            if key == -1:
                key = formats.addNew(code, Locale("en", "US", ""))
            cell.NumberFormat = key
    sheet.Annotations.insertNew(CellAddress(0, 1, 0), "单元格的批注")
    box = book.createInstance("com.sun.star.drawing.TextShape")
    sheet.DrawPage.add(box)
    box.setSize(Size(6000, 2000))
    box.setPosition(Point(2000, 5000))
    box.String = "表格中的文本框"
    area = Rectangle(9000, 5000, 8000, 6000)
    source = CellRangeAddress(0, 0, 0, 1, 5)
    sheet.Charts.addNewByName("chart", area, (source,), False, True)
    chart = sheet.Charts.getByIndex(0).EmbeddedObject
    chart.HasMainTitle = True
    chart.Title.String = "图表的标题"
    store(book, "notes.xlsx", "Calc MS Excel 2007 XML")
    store(book, "notes.xls", "MS Excel 97")
    store(book, "notes.ods", "calc8")
    store(book, "notes.fods", "OpenDocument Spreadsheet Flat XML")
    store(book, "locked.xls", "MS Excel 97", value("Password", "secret"))
    book.close(True)


def extras(desktop):
    """A text with notes, frames and pages that begin through a style."""
    from com.sun.star.awt import Size
    from com.sun.star.style.BreakType import PAGE_BEFORE
    from com.sun.star.text.ControlCharacter import PARAGRAPH_BREAK

    document = desktop.loadComponentFromURL("private:factory/swriter", "_blank", 0, ())
    document.DocumentProperties.Author = "GoodFiles"
    text = document.Text
    cursor = text.createTextCursor()
    styles = document.StyleFamilies
    page = styles.getByName("PageStyles").getByName("Standard")
    page.HeaderIsOn = page.FooterIsOn = True
    page.HeaderText.String = "页眉文字"
    page.FooterText.String = "页脚文字"
    heading = styles.getByName("ParagraphStyles").getByName("Heading 1")
    heading.BreakType = PAGE_BEFORE

    def insert(service, at=None, **properties):
        added = document.createInstance(f"com.sun.star.text.{service}")
        for name, contents in properties.items():
            setattr(added, name, contents)
        text.insertTextContent(at or cursor, added, False)
        return added

    def paragraph(contents, style="Standard"):
        cursor.ParaStyleName = style
        text.insertString(cursor, contents, False)
        text.insertControlCharacter(cursor, PARAGRAPH_BREAK, False)
        cursor.gotoEnd(False)

    cursor.ParaStyleName = "Standard"
    text.insertString(cursor, "带脚", False)
    insert("Footnote").String = "脚注的文字"
    text.insertString(cursor, "注的段落和尾", False)
    insert("Endnote").String = "尾注的文字"
    text.insertString(cursor, "注", False)
    text.insertControlCharacter(cursor, PARAGRAPH_BREAK, False)
    cursor.gotoEnd(False)
    text.insertString(cursor, "带批", False)
    insert("textfield.Annotation", Author="GoodFiles", Initials="GF", Content="批注的文字")
    text.insertString(cursor, "注的段落", False)
    text.insertControlCharacter(cursor, PARAGRAPH_BREAK, False)
    cursor.gotoEnd(False)
    text.insertString(cursor, "带文", False)
    frame = document.createInstance("com.sun.star.text.TextFrame")
    frame.setSize(Size(5000, 1500))
    text.insertTextContent(cursor, frame, False)
    frame.Text.String = "文本框的文字"
    text.insertString(cursor, "本框的段落", False)
    text.insertControlCharacter(cursor, PARAGRAPH_BREAK, False)
    cursor.gotoEnd(False)
    paragraph("留下删去的文字")
    cursor.gotoPreviousParagraph(False)
    cursor.goRight(2, False)
    cursor.goRight(4, True)
    document.RecordChanges = True
    cursor.String = ""
    document.RecordChanges = False
    cursor.gotoEnd(False)
    paragraph("可以分\u00ad开的\u00ad词")
    start = cursor.getStart()
    text.insertString(cursor, "漢字", False)
    ruby = text.createTextCursorByRange(start)
    ruby.gotoEnd(True)
    ruby.RubyText = "かんじ"
    text.insertControlCharacter(cursor, PARAGRAPH_BREAK, False)
    cursor.gotoEnd(False)
    cursor.RubyText = ""
    paragraph("第二页的标题", "Heading 1")
    paragraph("第二页的正文")
    paragraph("第三页的标题", "Heading 1")
    paragraph("第三页的正文")
    store(document, "extras.odt", "writer8")
    store(document, "extras.fodt", "OpenDocument Text Flat XML")
    store(document, "extras.docx", "Office Open XML Text")
    store(document, "extras.doc", "MS Word 97")
    store(document, "extras.rtf", "Rich Text Format")
    document.close(True)


def with_office():
    """What needs the running program."""
    process, desktop = office()
    notes(desktop)
    extras(desktop)
    desktop.terminate()
    process.wait()


def picture(name, width, height):
    """A drawing whose colours show whether it is upright."""
    image = Image.new("RGB", (width, height), "#2f6fde")
    ImageDraw.Draw(image).rectangle((0, 0, width // 2, height // 2), fill="#f2b632")
    path = os.path.join(work, name)
    image.save(path)
    return path


def styled_report():
    document = docx.Document()
    style = document.styles["Normal"]
    style.font.name = FONT
    style.element.rPr.rFonts.set(qn("w:eastAsia"), FONT)
    document.add_heading("产品说明", 0)
    document.add_heading("第一章", 1)
    line = document.add_paragraph("普通，")
    line.add_run("粗体").bold = True
    line.add_run("，")
    line.add_run("斜体").italic = True
    line.add_run("，")
    line.add_run("下划线").underline = True
    line.add_run("，")
    line.add_run("删除线").font.strike = True
    line.add_run("。")
    document.add_heading("步骤", 2)
    for style, text in [
        ("List Number", "打开文件夹"),
        ("List Number", "选择文件"),
        ("List Bullet", "图片"),
        ("List Bullet 2", "照片"),
    ]:
        document.add_paragraph(text, style)
    link = document.add_paragraph("网站：")
    for address, text in [("https://example.com/help", "帮助"), ("file:///secret", "本机文件")]:
        mark = OxmlElement("w:hyperlink")
        kind = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink"
        mark.set(qn("r:id"), document.part.relate_to(address, kind, is_external=True))
        run = link.add_run(text)
        mark.append(run._r)
        link._p.append(mark)
    document.add_picture(picture("drawing.png", 120, 80))
    document.inline_shapes[0]._inline.docPr.set("descr", "两种颜色的图")
    table = document.add_table(2, 2, "Table Grid")
    for cell, text in zip(table._cells, ["名称", "大小", "照片", "3 MB"]):
        cell.text = text
    path = os.path.join(work, "styled.docx")
    sign(document.core_properties)
    document.core_properties.title = "产品说明"
    document.save(path)
    shutil.copy(path, here)
    convert(path, "odt", "epub")


def styled_slides():
    show = pptx.Presentation()
    slide = show.slides.add_slide(show.slide_layouts[1])
    slide.shapes.title.text = "计划"
    frame = slide.placeholders[1].text_frame
    frame.text = "第一项"
    inner = frame.add_paragraph()
    inner.text = "细节"
    inner.level = 1
    slide = show.slides.add_slide(show.slide_layouts[6])
    shape = slide.shapes.add_picture(picture("drawing.png", 120, 80), 0, 0)
    shape._element.nvPicPr.cNvPr.set("descr", "两种颜色的图")
    table = slide.shapes.add_table(2, 2, 0, 1500000, 3000000, 800000).table
    for cell, text in zip(table.iter_cells(), ["季度", "数量", "一", "25"]):
        cell.text = text
    path = os.path.join(work, "styled.pptx")
    sign(show.core_properties)
    show.save(path)
    shutil.copy(path, here)
    convert(path, "odp")


def formats():
    book = openpyxl.Workbook()
    page = book.active
    page.title = "格式"
    moment = datetime.datetime(2026, 3, 5, 14, 7, 9)
    for row, (value, code) in enumerate(
        [
            (1234567.891, "#,##0.00"),
            (0.256, "0.0%"),
            (moment, "yyyy-mm-dd"),
            (moment, "h:mm:ss"),
            (moment, "yyyy\"年\"m\"月\"d\"日\""),
            (-1234.5, '"¥"#,##0.00;[Red]("¥"#,##0.00)'),
            (0.1 + 0.2, "General"),
            (12345, "0.00E+00"),
            (True, "General"),
            ("00123", "@"),
            (1.5, "[h]:mm"),
        ],
        1,
    ):
        page.cell(row, 2, value).number_format = code
    many = book.create_sheet("很多行")
    for row in range(1, 1001):
        many.append([row, f"第 {row} 行"])
    path = os.path.join(work, "formats.xlsx")
    sign(book.properties)
    book.save(path)
    convert(path, "xlsx", "xls", "ods")


def outlined_pdf():
    page = canvas.Canvas(os.path.join(here, "outline.pdf"), pagesize=(595, 842))
    page.setTitle("目录示例")
    page.setAuthor("GoodFiles")
    # A font that every reader has to bring along itself.
    pdfmetrics.registerFont(UnicodeCIDFont("STSong-Light"))
    for number, (level, title) in enumerate([(0, "第一章"), (1, "第一节"), (0, "第二章")], 1):
        page.bookmarkPage(str(number))
        page.addOutlineEntry(title, str(number), level)
        page.setFont("STSong-Light", 24)
        page.drawString(72, 740, title)
        page.setFont("Helvetica", 14)
        page.drawString(72, 700, f"Page {number} of the example, with a word that con-")
        page.drawString(72, 682, "tinues here. Colours and lines follow.")
        page.setFillColorRGB(0.18, 0.44, 0.87)
        page.rect(72, 560, 200, 80, stroke=0, fill=1)
        page.setFillColorRGB(0, 0, 0)
        page.line(72, 540, 400, 500)
        page.drawImage(picture("drawing.png", 120, 80), 300, 560, 120, 80)
        if number == 3:
            # The library exchanges width and height of a rotated page.
            page.setPageSize((842, 595))
            page.setPageRotation(90)
        page.showPage()
    page.save()


ALL = [
    report, slides, sheets, small_pdfs, writing, mixed, joined, with_office, styled_report,
    styled_slides, formats, outlined_pdf,
]
for create in ALL:
    if not sys.argv[1:] or create.__name__ in sys.argv[1:]:
        create()
shutil.rmtree(work)
