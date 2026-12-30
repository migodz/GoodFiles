# 拼音与繁简数据

`generate.mjs` 由以下公开数据生成本目录的数据文件，请勿手动修改。

| 文件 | 内容 | 来源 | 许可证 |
| --- | --- | --- | --- |
| `pinyin.txt` | 每行一个音节，其后依次为以该音节为常用读音的汉字和以其为其他读音的汉字，`ü` 写作 `v` | [pinyin-data](https://github.com/mozillazg/pinyin-data) 0.16.0，其数据取自 [Unihan](https://www.unicode.org/charts/unihan.html) | [MIT](LICENSE-pinyin-data)、[Unicode](LICENSE-unihan) |
| `simplified.txt` | 每行一个繁体字或异体字，及对应的简体字 | [OpenCC](https://github.com/BYVoid/OpenCC) 1.2.0 | Apache-2.0，与本仓库相同 |
| `accents.txt` | 每行一个基本字符，及带重音或宽度不同的写法 | JavaScript 引擎内置的 Unicode 规范化数据 | [Unicode](LICENSE-unihan) |

- 读音取自《通用规范汉字字典》《现代汉语词典》《现代汉语频率词典》和 Unihan 的常用读音，不含仅见于古籍的读音，以免产生无关的匹配结果。
- 常用读音取自《通用规范汉字表》的读音数据；其中没有的字，取 Unihan 的 kMandarin。
- 收录 U+3400 至 U+9FFF 的汉字、“〇”，以及《通用规范汉字表》中的其他汉字。
- 繁体字对应多个简体字时，取最常用的一个。这些对照只用于比较，不改变显示，因此“瞭”“藉”“覆”等在简体文本中也使用的字同样视为与“了”“借”“复”相同。
- 繁体字和异体字同时具有对应简体字的读音，并以其常用读音为准，例如“鉆石”可以按“钻石”输入。
- 不含“广”与“厂”的读音 `an`。
- `generate.mjs` 另补充“著”与“着”、“帐”与“账”、“甚”与“什”。
