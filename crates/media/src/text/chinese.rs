//! Chinese in GBK, told from other old encodings by how common its characters are. Nearly all
//! pairs of bytes above ASCII are characters of GBK, so that Korean or Russian words are valid
//! in it, too, but they become rare characters.

use encoding_rs::GBK;
use std::sync::OnceLock;

/// About 1800 characters that make up nearly all of an ordinary text and of names, in the order of
/// GB 2312. A few that are frequent Korean syllables are left out.
const COMMON: &str = "\
    啊埃哎癌矮碍爱安按岸案傲奥把爸白柏百败拜班般颁板版半邦帮包保堡饱宝抱报暴豹杯碑悲北背贝倍备被\
    本笨崩比笔毕币闭必避边编便变辩标表别彬斌兵冰柄丙饼炳病并播波博搏泊补不布步部裁才财踩采彩菜蔡\
    餐参残灿舱仓藏操糙曹草策侧册测层插叉茶查察差拆铲产昌场尝常长厂畅唱超朝吵炒车扯撤彻辰尘晨沉陈\
    衬撑称橙成程诚吃持迟耻尺充冲虫崇仇绸臭初出厨除础储触处川传船串窗床创锤垂春唇纯蠢磁慈瓷词此次\
    聪从凑粗醋崔翠村存寸搓错达答打大傣戴带代袋待担单但淡诞弹蛋当党档刀岛导到稻道德得的灯登等瞪凳\
    邓低迪敌笛抵底地第帝弟递点典电店殿调蝶叠丁盯钉顶定订丢东冬董动栋冻斗豆逗都独读杜度渡妒端短段\
    断缎队对蹲顿多惰鹅娥恶鄂饿而儿耳尔二发法帆翻繁反返范贩犯饭芳方房访放菲非啡飞芬分坟粉份封蜂峰\
    锋风冯凤佛否夫扶幅符服浮福腐副覆赋复傅父腹负富附该改概盖甘肝感敢刚钢缸港高膏糕稿告哥歌割格隔\
    个各给根跟耕更庚工攻功龚供公宫共勾狗构购够姑鼓古骨股故顾固瓜关官冠观管馆罐贯光广规归龟轨鬼桂\
    柜跪贵滚锅郭国果过哈孩海韩含涵寒函喊汉杭航豪毫郝好耗号浩喝荷核禾和何合河鹤贺嘿黑很恨横哄红喉\
    侯猴厚候后忽壶胡狐糊湖虎护互沪户花华滑画划化话坏欢环还缓换焕慌黄皇灰辉恢回慧惠会汇绘婚魂混活\
    火获或货击基机鸡绩辑集及即级几己技冀季祭剂济寄寂计记际继纪嘉夹佳家加贾甲假价架驾嫁监坚间兼肩\
    检简剪减见键箭件健舰渐建僵姜将江疆蒋奖酱降蕉焦胶交骄脚角饺教较叫接街阶截节杰捷结解姐戒界届巾\
    金今津紧仅进禁近尽茎晶京惊精经警景静境敬镜径靖究久酒救旧舅就居菊局拒据巨具距锯句剧鹃娟觉决绝\
    均菌钧军郡骏咖卡开凯看康扛抗考烤靠科咳可渴克刻客课肯恳空恐孔控口哭苦库裤跨块筷快宽框矿况亏窥\
    馈溃坤困括扩廓阔拉辣来赖蓝栏兰览懒狼浪劳老乐雷蕾磊类冷梨离理李里礼莉丽历利例立力联莲连帘脸链\
    恋粮凉梁良两量亮僚疗辽了廖料列猎琳林霖临邻赁玲零灵领另令留刘流柳六龙楼卢炉鲁露路鹿录陆驴吕旅\
    律率滤绿略轮论螺罗骡落骆络妈麻码马嘛吗买麦卖满曼慢漫芒猫毛冒帽贸么梅煤没眉每美妹门们萌蒙猛梦\
    孟米密棉眠免面苗描秒庙妙民敏明铭名命摸模膜魔末墨默漠陌谋某母墓幕慕木目拿哪那娜奶南难囊脑闹呢\
    内嫩能拟你腻年鸟尿您宁拧牛扭钮浓农怒女暖诺呕趴爬怕拍排牌潘盘判庞炮跑泡培赔配佩沛喷盆彭朋鹏捧\
    碰批啤皮匹偏片骗瓢票瞥拼频贫品乒苹萍平瓶评屏婆魄扑葡朴普谱瀑期妻漆其奇歧齐起启契器气弃洽迁签\
    谦钱钳前浅嵌歉枪墙强抢桥瞧乔巧切且侵秦琴勤青轻清情请庆琼穷秋邱球求区曲驱取娶趣去权泉全拳券缺\
    却榷确雀裙然燃染壤让仁人任认仍日蓉荣融容揉肉如辱入软蕊瑞锐闰若赛三伞色森莎杀沙筛珊山删衫陕善\
    扇伤商上尚烧勺少邵蛇舌摄射涉社设伸身深神沈审肾声生升省盛剩胜圣师失狮湿诗十石时什食实识史使始\
    式示士世事是适释市室视试收手首守授售受蔬殊输叔舒淑书熟署鼠属术述树束数刷衰帅双谁水睡税顺说硕\
    烁斯撕思私司丝死寺四似饲松送宋讼搜嗽苏俗素速宿诉肃酸算随岁孙损缩索锁所塌他它她塔胎台太态滩谭\
    谈毯汤唐糖躺涛萄桃讨套特腾踢提题体替嚏天添填田甜挑条眺跳贴铁厅听停庭通桐同童桶统痛偷投头透突\
    图途土吐兔推腿退吞拖托脱驼袜外丸完碗晚万汪王亡网望韦围唯为维委伟尾未蔚胃喂魏位卫温蚊文稳问翁\
    我卧握乌屋无吾吴武五午舞戊晤物务误熙析西吸息希悉夕媳喜洗系隙戏细虾霞狭下夏吓先仙鲜咸贤衔显险\
    现献县羡陷限线相香箱湘乡翔祥详想响享项巷像向象萧销消宵晓小校笑效些鞋协斜写蟹谢欣辛新心信星兴\
    型形行醒性姓凶胸雄熊休修秀需虚须徐许旭序婿绪续轩宣悬旋选靴薛学雪血循旬询训压押鸦鸭呀芽牙雅亚\
    咽烟盐严研延言颜阎炎沿眼演艳燕雁焰验央杨羊洋阳痒养样邀腰妖瑶遥姚药要爷也页业叶夜一医依衣夷遗\
    移仪姨椅蚁倚已乙以易亿役逸疫意毅义益溢议译异因音阴银饮尹引隐印英鹰应莹蝇迎盈影颖硬映泳涌永勇\
    用优由邮油游有友右佑又幼于愚余鱼渝渔雨与宇语羽玉域遇欲狱誉浴预豫元袁原援园员圆源缘远愿怨院约\
    越钥粤月悦阅云允运韵孕宰载再在暂赞葬早皂灶责择则泽贼增曾炸摘窄债粘展栈占战站章张掌丈账胀障找\
    赵照罩遮折者这浙珍真针枕诊振镇阵蒸征争整正政帧症郑证芝枝支知汁之职直植执值侄址指止只纸志至致\
    置制智质治中钟终种重众周州昼骤朱猪逐竹烛煮主柱助住注祝抓拽专砖转庄装撞壮状追缀准捉拙桌着资紫\
    子自字踪总纵邹走租足族组嘴醉最罪尊昨左做作坐座伽倩冥馨懿芸芷苒茜茗莓菁萱蓓薇奕岚怡恺泓滢潇妍\
    婧媛婷嫣骁绮珂琪琦琛瑜瑾璇璐韬梓楠榕昊昕晟晖晗曦炜炫烨焱煜祺淼睿钊钰皓笙筱雯鑫麒麟";

/// The rows of GB 2312 with characters, each of which has 94.
const ROWS: std::ops::RangeInclusive<u8> = 0xB0..=0xF7;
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
    /// Built once, because a mail asks for every line of its header.
    pub fn get() -> &'static Self {
        static CHINESE: OnceLock<Chinese> = OnceLock::new();
        CHINESE.get_or_init(Self::new)
    }

    fn new() -> Self {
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
                    // The end of a long text may be cut off.
                    let is_cut = rest.len() == 1 && all >= 10;
                    broken += usize::from(was_whole && !is_cut);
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
