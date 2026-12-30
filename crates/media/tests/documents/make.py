"""Creates the documents in this folder. Needs LibreOffice, python-docx, python-pptx, openpyxl,
reportlab and the GNU Unifont font (OFL-1.1). All contents are written for this purpose."""

import datetime
import os
import shutil
import subprocess
import tempfile

import docx
import openpyxl
import pptx
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from reportlab.lib.pdfencrypt import StandardEncryption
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


report()
slides()
sheets()
small_pdfs()
shutil.rmtree(work)
