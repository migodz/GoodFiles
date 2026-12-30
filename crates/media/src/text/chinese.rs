//! Chinese in GBK, told from other old encodings by how common its characters are. Nearly all
//! pairs of bytes above ASCII are characters of GBK, so that Korean or Russian words are valid
//! in it, too, but they become rare characters.

use encoding_rs::GBK;

/// About 1500 characters that make up nearly all of an ordinary text, in the order of GB 2312.
const COMMON: &str = "\
    啊埃哎矮碍爱安按岸案傲奥把爸白柏百败拜班般颁板版半帮包保饱抱报暴豹杯碑悲北背倍备被本笨崩比笔\
    毕币闭必臂避边编便变标表别兵柄丙病并播波博搏补不布步部裁才财踩采菜蔡参残舱仓藏操糙曹草策侧册\
    测层插叉茶查察差拆产昌场尝常长唱超朝吵炒车扯撤彻尘晨沉陈撑称橙成程诚吃持迟耻尺充冲虫崇仇绸臭\
    初出除础储触处川传船串窗床创垂春唇纯蠢磁慈词此次聪从凑粗崔村存寸搓错达打大傣戴带代袋待担单但\
    淡诞弹当党档刀岛导到稻道盗德得的灯登等瞪凳邓低敌笛抵底地第帝弟递点典电殿调蝶叠丁盯顶定订丢东\
    冬董动冻斗豆逗都独读杜度渡妒端短段断缎队对蹲顿多惰鹅恶鄂饿而儿尔二发法帆翻繁反返范贩犯饭方房\
    访放非分坟份蜂风冯佛否夫扶幅符服浮副覆赋复傅父腹负富附该改概盖甘感敢缸港高稿告哥歌割格隔个各\
    给根跟耕更庚工攻功龚供公宫共勾狗构购够姑鼓骨股顾固瓜关官冠观管贯光广规归龟轨鬼柜跪贵滚锅郭国\
    果过哈孩海韩含寒函喊汉杭航豪毫郝好耗号喝荷核和何合河鹤贺嘿黑很恨横哄红喉侯猴厚候后忽壶胡狐糊\
    湖虎护互沪户花华滑画划化话坏欢环还缓换慌黄皇灰恢回慧会汇绘婚魂混活获或货击基机鸡绩辑集及即级\
    几己技冀季祭济寄寂计记际继纪夹家加贾甲假价架嫁监坚间兼肩检简剪减见键箭件健舰渐建僵姜将江疆蒋\
    奖降蕉焦交骄脚角教较叫接街阶截节杰捷结解姐界届巾金今津紧仅进禁近尽茎京惊精经警景静境敬径究久\
    酒救旧舅就居菊局拒据巨具距句剧鹃觉决绝均军郡卡开看康扛考烤靠科咳可渴克刻客课肯恳空恐孔控口哭\
    苦库裤跨块筷快宽框矿况亏窥馈溃困括扩廓阔拉辣来赖蓝栏兰览懒狼浪劳老乐雷类梨黎离理李里礼历利例\
    立力联莲连脸链恋粮凉梁良两量亮僚疗辽了廖料列猎林临邻赁零灵领另令留刘流柳六龙楼卢鲁露路鹿录陆\
    驴吕旅律率滤绿略轮论罗骡落骆络妈麻码马嘛吗买麦卖满慢漫猫毛冒帽贸么梅煤没眉每美妹门们蒙猛梦孟\
    米密棉眠免面描秒庙妙民明名命摸模魔末默漠陌谋某母墓暮幕慕木目牧拿哪那奶南难闹呢内嫩能泥拟你腻\
    年鸟您拧牛扭钮浓农怒女暖呕趴爬怕拍排牌潘盘判庞炮跑配佩喷盆彭朋鹏捧碰批皮匹偏片骗票瞥拼频贫品\
    苹平瓶评屏婆魄扑朴普谱瀑期妻其奇歧齐起启契器气弃洽迁签谦钱前浅嵌歉枪墙强抢桥瞧乔巧切且侵秦琴\
    勤青轻清情请庆穷秋邱球求区曲驱取娶趣去权全拳券缺却榷确雀裙然燃染壤让仁人任认仍日荣融容揉肉如\
    辱入软闰赛三色杀沙筛山删衫陕善伤商上尚烧勺少邵蛇舌摄射涉社设伸身深神沈审声生升省盛剩胜师失狮\
    湿诗十石时什实识史使始式示士世事是适释市视试收手首守授售受蔬殊输叔舒书熟署鼠属术述树束数刷衰\
    双谁水睡税顺说硕斯撕思私司丝死寺四似饲松送宋讼搜嗽苏俗素速宿诉肃酸算随岁孙损缩索锁所塌他它她\
    塔踏胎台太态滩谭谈汤唐糖躺涛桃讨套特腾踢提题体替嚏天添填田甜挑条眺跳贴铁厅听停庭通同童桶统痛\
    偷投头透突图途土吐兔推腿退吞拖脱驼袜外完碗晚万汪王亡网望围唯为维委伟尾未喂魏位卫温蚊文稳问翁\
    我卧握乌屋无吾吴武五午舞戊晤物务误析西吸息希悉夕媳喜系隙戏细狭下夏吓先仙鲜咸衔显险现县羡陷限\
    线相香箱湘乡翔详想响享项巷像向象萧销消宵小校笑效些鞋协斜写谢辛新心信星兴型形行醒性姓凶胸雄熊\
    休修需虚须徐许序婿绪续宣悬旋选薛学雪血循旬询训压押鸦鸭呀芽亚咽烟盐严研岩延言颜阎炎沿眼演燕焰\
    验央杨羊洋痒养样腰妖遥姚药要爷也页业叶夜一医依衣夷遗移仪姨椅蚁倚已乙以易亿役意义益溢议译异因\
    音阴银饮尹引隐印英鹰应蝇迎盈影硬映泳涌永勇用优由邮油游有友右又幼于愚余鱼渝渔雨与语域遇欲狱誉\
    预豫元袁原援员圆源缘愿怨院约越钥粤月阅云允运孕宰载再在暂葬早责择则贼增曾炸摘窄债粘展栈占战站\
    张掌丈账胀障找赵照罩遮折者这浙真针诊振镇阵蒸征争整正政帧郑证枝支知之职直植执值侄址指止只志至\
    致置制智质治中钟终种重众周州昼骤朱猪逐竹煮主柱助住注抓拽专转庄装撞壮状追缀准捉拙桌着资紫子自\
    字踪总纵邹走租足族组嘴最罪尊昨左做作坐";

/// The part of GB 2312 with the characters that are used most: these rows of 94 characters.
const ROWS: std::ops::RangeInclusive<u8> = 0xB0..=0xD7;
const ROW: usize = 94;
/// So much of a long text tells enough.
const SAMPLE: usize = 1 << 16;

enum Step {
    /// ASCII and punctuation, which tell nothing.
    Neutral(usize),
    Common,
    Rare(usize),
    /// A byte that belongs to no character.
    Broken,
}

pub struct Chinese {
    common: Vec<bool>,
}

impl Chinese {
    pub fn new() -> Self {
        let mut common = vec![false; ROWS.len() * ROW];
        for pair in GBK.encode(COMMON).0.as_chunks::<2>().0 {
            if let Some(common) = place(*pair).and_then(|place| common.get_mut(place)) {
                *common = true;
            }
        }
        Self { common }
    }

    fn is_common(&self, pair: [u8; 2]) -> bool {
        place(pair).is_some_and(|place| self.common.get(place) == Some(&true))
    }

    /// Whether this is an ordinary Chinese text. A few broken bytes do not matter, nor does a
    /// beginning or an end in the middle of a character.
    pub fn is(&self, bytes: &[u8]) -> bool {
        let mut rest = &bytes[..bytes.len().min(SAMPLE)];
        let (mut common, mut all, mut broken) = (0, 0, 0);
        let mut whole = true;
        while !rest.is_empty() {
            let step = self.step(rest);
            // Both halves of a character are one mistake.
            let was_whole = std::mem::replace(&mut whole, !matches!(step, Step::Broken));
            let length = match step {
                Step::Neutral(length) => length,
                Step::Common => {
                    common += 1;
                    all += 1;
                    2
                }
                Step::Rare(length) => {
                    all += 1;
                    length
                }
                Step::Broken => {
                    broken += usize::from(was_whole && rest.len() > 1);
                    1
                }
            };
            rest = &rest[length..];
        }
        // Of the pairs of bytes in other texts, less than a third look common.
        let enough = if all < 50 {
            common * 8 >= all * 7
        } else {
            common * 2 >= all
        };
        all > 0 && enough && broken * 10 <= all
    }

    /// Decodes a text. After a lost byte, a decoder takes the second half of
    /// each character for the first until the next space or line.
    pub fn decode(&self, bytes: &[u8]) -> String {
        let mut text = String::with_capacity(bytes.len());
        for line in bytes.split_inclusive(|byte| *byte == b'\n') {
            // A line may begin in the middle of a character and still seem whole.
            let begins = !matches!(self.step(line), Step::Broken);
            let whole = GBK.decode_without_bom_handling_and_without_replacement(line);
            if let Some(whole) = whole.filter(|_| begins) {
                text.push_str(&whole);
                continue;
            }
            let mut rest = line;
            while !rest.is_empty() {
                let (part, after) = match self.step(rest) {
                    Step::Neutral(length) | Step::Rare(length) => rest.split_at(length),
                    Step::Common => rest.split_at(2),
                    Step::Broken => {
                        text.push('\u{FFFD}');
                        rest = &rest[1..];
                        continue;
                    }
                };
                text.push_str(&GBK.decode_without_bom_handling(part).0);
                rest = after;
            }
        }
        text
    }

    /// The first character of a text that is not empty.
    fn step(&self, bytes: &[u8]) -> Step {
        let step = match *bytes {
            [0..=0x7F, ..] => return Step::Neutral(1),
            [first, second, ..] if self.is_common([first, second]) => return Step::Common,
            [0xA1 | 0xA3, 0xA1..=0xFE, ..] => Step::Neutral(2),
            [0x81..=0xFE, 0x40..=0x7E | 0x80..=0xFE, ..] => Step::Rare(2),
            // The rest of Unicode, in GB 18030.
            [0x81..=0xFE, 0x30..=0x39, 0x81..=0xFE, 0x30..=0x39, ..] => Step::Rare(4),
            _ => return Step::Broken,
        };
        match self.ahead(bytes) < 2 && self.ahead(&bytes[1..]) >= 5 {
            true => Step::Broken,
            false => step,
        }
    }

    /// How many of the next characters are common, of six.
    fn ahead(&self, bytes: &[u8]) -> usize {
        let pairs = bytes.as_chunks::<2>().0.iter().take(6);
        pairs.filter(|pair| self.is_common(**pair)).count()
    }
}

fn place([row, column]: [u8; 2]) -> Option<usize> {
    let column = usize::from(column.checked_sub(0xA1)?);
    let is_place = ROWS.contains(&row) && column < ROW;
    is_place.then(|| usize::from(row - ROWS.start()) * ROW + column)
}
