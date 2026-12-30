# 拼音与繁简数据

`generate.mjs` 由以下公开数据生成本目录的两个文件，请勿手动修改。

| 文件 | 内容 | 来源 | 许可证 |
| --- | --- | --- | --- |
| `pinyin.txt` | 每行一个音节及读作该音节的全部汉字，`ü` 写作 `v` | [pinyin-data](https://github.com/mozillazg/pinyin-data) 0.16.0，其数据取自 [Unihan](https://www.unicode.org/charts/unihan.html) | [MIT](LICENSE-pinyin-data)、[Unicode](LICENSE-unihan) |
| `simplified.txt` | 每行一个繁体字及对应的简体字 | [OpenCC](https://github.com/BYVoid/OpenCC) 1.2.0 | Apache-2.0，与本仓库相同 |

- 读音取自《通用规范汉字字典》《现代汉语词典》《现代汉语频率词典》和 Unihan 的常用读音，不含仅见于古籍的读音，以免产生无关的匹配结果。
- 收录 U+3400 至 U+9FFF 的汉字、“〇”，以及《通用规范汉字表》中的其他汉字。
- 繁体字对应多个简体字时，取最常用的一个；简体文本中同样使用的字（如“著”“瞭”）保持不变。
