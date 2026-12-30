use pinyin::ToPinyinMulti;
use rayon::prelude::*;
use std::collections::HashMap;
use std::time::Instant;

// ---------- index ----------
// Name stored as u16 codes: ASCII lowercased < 0x80; hanzi -> 0x4E00 plane kept; per-char reading table outside.
struct Tables { syl: Vec<Vec<u8>>, readings: Vec<[u16;4]> } // readings indexed by cp-0x4E00, 0xFFFF = none
fn tables() -> Tables {
    let mut syl: Vec<Vec<u8>> = vec![]; let mut ids: HashMap<String,u16> = HashMap::new();
    let mut readings = vec![[0xFFFFu16;4]; 0x5200];
    for cp in 0x4E00u32..0xA000 {
        let c = char::from_u32(cp).unwrap();
        if let Some(m) = c.to_pinyin_multi() {
            let mut k = 0; let mut seen: Vec<u16> = vec![];
            for p in m { let s = p.plain().replace('ü',"v");
                let n = ids.len() as u16; let id = *ids.entry(s.clone()).or_insert_with(||{syl.push(s.into_bytes()); n});
                if !seen.contains(&id) && k<4 { readings[(cp-0x4E00) as usize][k]=id; k+=1; seen.push(id);} }
        }
    }
    Tables{syl,readings}
}
#[inline] fn bit(b:u8)->u32{ match b { b'a'..=b'z'=>(b-b'a') as u32, b'0'..=b'9'=>26+(b-b'0') as u32/2, _=>31 } }
#[inline] fn hb(u:u16)->u64{ 1u64<<(32+((u as u32).wrapping_mul(0x9E3779B1)>>27)) }
struct Index { text: Vec<u16>, off: Vec<u32>, any: Vec<u64>, start: Vec<u64> }
fn build(names:&[String], t:&Tables)->Index{
    let mut ix=Index{text:vec![],off:vec![0],any:vec![],start:vec![]};
    for n in names {
        let (mut a,mut s)=(0u64,0u64);
        for u in n.encode_utf16(){ let u = if u<128 {(u as u8).to_ascii_lowercase() as u16} else {u}; ix.text.push(u);
            if u<128 { a|=1u64<<bit(u as u8); s|=1u64<<bit(u as u8);} else {a|=hb(u); s|=hb(u);} if u<128 {} 
            else if (0x4E00..0xA000).contains(&u){ for &r in &t.readings[(u-0x4E00) as usize]{ if r==0xFFFF{break} let y=&t.syl[r as usize]; s|=1u64<<bit(y[0]); for &b in y{a|=1u64<<bit(b);} } } }
        ix.off.push(ix.text.len() as u32); ix.any.push(a); ix.start.push(s);
    } ix
}
// ---------- query ----------
struct Query{ q:Vec<u16>, any:u64, first:u64, lcp:Vec<u8> /*syl*len*/, m:usize }
fn query(s:&str,t:&Tables)->Query{
    let q:Vec<u16>=s.to_lowercase().encode_utf16().filter(|&c|c!=32&&c!=39).collect(); let m=q.len();
    let mut any=0u64; for &c in &q{ if c<128{any|=1u64<<bit(c as u8);} else {any|=hb(c);} }
    let first= if q[0]<128 {1u64<<bit(q[0] as u8)} else {hb(q[0])};
    let mut lcp=vec![0u8;t.syl.len()*m];
    for (i,y) in t.syl.iter().enumerate(){ for p in 0..m{ let mut k=0; while k<y.len()&&p+k<m&&q[p+k]==y[k] as u16{k+=1} lcp[i*m+p]=k as u8; } }
    Query{q,any,first,lcp,m}
}
// Contiguous match. Returns tier: 0 none, 3 prefix+complete name stem, 2 prefix, 1 inside. Bits: state i = i query units consumed.
#[inline] fn step(mut st:u64,u:u16,q:&Query,t:&Tables)->u64{
    let mut nx=0u64;
    if u<128 || !(0x4E00..0xA000).contains(&u) { while st!=0{ let i=st.trailing_zeros() as usize; st&=st-1; if i<q.m&&q.q[i]==u{nx|=2<<i;} } return nx; }
    let rs=&t.readings[(u-0x4E00) as usize];
    while st!=0{ let i=st.trailing_zeros() as usize; st&=st-1; if i>=q.m{continue}
        if q.q[i]==u {nx|=2<<i;}
        for &r in rs{ if r==0xFFFF{break} let l=q.lcp[r as usize*q.m+i] as u32; nx|=(((1u64<<l)-1)<<1)<<i; } }
    nx
}
fn matches(n:&[u16],q:&Query,t:&Tables)->u8{
    let goal=1u64<<q.m; let mut st=1u64;
    for &u in n { st=step(st,u,q,t); if st&goal!=0{return 2} if st==0{break} }
    let mut st=0u64; for &u in n { st=step(st|1,u,q,t); if st&goal!=0{return 1} } 0
}
// Fuzzy: gaps between characters allowed (subsequence over name chars)
fn fuzzy(n:&[u16],q:&Query,t:&Tables)->bool{ let goal=1u64<<q.m; let mut st=1u64; for &u in n{ st|=step(st,u,q,t); if st&goal!=0{return true} } false }

fn corpus(n:usize)->Vec<String>{
    let words="秋季 画册 项目 计划书 印刷 预算 版式 设计 封面 备选 拍摄 脚本 采访 录音 花絮 剪辑 图片 清单 素材 合同 报价 归档 样片 参考 资料 下载 会议 纪要 财务 报表 年度 总结 客户 需求 说明 测试 用例 发布 重庆 银行 音乐 视频 课程 作业 论文 初稿 终稿 修改 备份 照片 旅行 家庭 发票 简历 申请 材料 系统 架构 方案 数据 分析 市场 调研 产品 原型 用户 手册 培训 教程 长城 行业 重要 调整 乐谱 朝阳 工作室 摘要 主页 资源 纸样 展映".split(' ').collect::<Vec<_>>();
    let mut en:Vec<String>=vec![]; // real names from this container
    fn walk(p:&std::path::Path,o:&mut Vec<String>){ if o.len()>600_000{return} if let Ok(r)=std::fs::read_dir(p){ for e in r.flatten(){ if let Ok(n)=e.file_name().into_string(){o.push(n);} if e.file_type().map(|t|t.is_dir()).unwrap_or(false){walk(&e.path(),o)} } } }
    for d in ["/usr","/opt"]{walk(std::path::Path::new(d),&mut en);}
    let ex=[".docx",".pdf",".xlsx",".png",".jpg",".mp4",".txt",".psd",""];
    let mut s=0x9E3779B97F4A7C15u64; let mut r=||{s^=s<<13;s^=s>>7;s^=s<<17;s as usize};
    (0..n).map(|i| if i%5<2 { let k=2+r()%3; let mut x=String::new(); for _ in 0..k{x+=words[r()%words.len()]; if r()%6==0{x.push('_')}} if r()%3==0{x+=&format!("{}",r()%3000)} x+=ex[r()%ex.len()]; x } else { en[r()%en.len()].clone() }).collect()
}
fn top(ix:&Index,q:&Query,t:&Tables,k:usize)->Vec<(i32,u32)>{ let n=ix.any.len(); let ch=16384;
    let mut v:Vec<(i32,u32)>=(0..n.div_ceil(ch)).into_par_iter().flat_map_iter(|c|{ let mut b:Vec<(i32,u32)>=vec![]; let mut cut=i32::MIN;
        for i in c*ch..((c+1)*ch).min(n){ if ix.any[i]&q.any!=q.any{continue} let nm=&ix.text[ix.off[i] as usize..ix.off[i+1] as usize];
            let tier=if ix.start[i]&q.first==q.first{matches(nm,q,t)}else{0}; let tier=if tier==0 {if fuzzy(nm,q,t){0}else{continue}} else {tier};
            let sc=tier as i32*1000-nm.len() as i32; if sc<=cut{continue} b.push((sc,i as u32));
            if b.len()>=k*2{ b.select_nth_unstable_by(k-1,|a,b|b.cmp(a)); b.truncate(k); cut=b.iter().map(|x|x.0).min().unwrap_or(cut);} }
        b}).collect();
    v.par_sort_unstable_by(|a,b|b.cmp(a)); v.truncate(k); v }
fn main(){
    let t=tables(); println!("syllables {}",t.syl.len());
    // correctness
    let cases=[("摘要_项目计划.docx","zy",1),("在文件资源管理器中打开","zy",1),("转到主页","zy",1),("纸样清单.xlsx","zhiy",1),("画册版式 V3.pdf","huaceb",1),("画册版式 V3.pdf","hcbans",1),("画册版式 V3.pdf","画cebs",1),("重庆银行.pdf","cqyh",1),("重庆银行.pdf","chongqingyinhang",1),("重要.txt","zhongy",1),("音乐.mp3","yinyue",1),("项目计划书.docx","xmjhs",1),("项目计划书.docx","xiangmujh",1),("西安.txt","xian",1),("先.txt","xian",1),("绿色.txt","lvse",1),("report.pdf","zy",0),("画册版式.pdf","cehua",0)];
    for (n,q,e) in cases{ let nn:Vec<u16>=n.to_lowercase().encode_utf16().collect(); let m=matches(&nn,&query(q,&t),&t); if (m>0)!=(e>0){println!("MISMATCH {n} {q} got {m}")} }
    let args:Vec<String>=std::env::args().skip(1).collect();
    let names:Vec<String>=if args.is_empty(){corpus(1_000_000)}else{ use std::sync::Mutex; let o=Mutex::new(vec![]); fn w(p:std::path::PathBuf,o:&Mutex<Vec<String>>){ let mut l=vec![]; let mut d=vec![]; if let Ok(r)=std::fs::read_dir(&p){for e in r.flatten(){ if let Ok(ft)=e.file_type(){ if ft.is_dir()&&!ft.is_symlink(){d.push(e.path())} } l.push(e.file_name().to_string_lossy().into_owned());}} o.lock().unwrap().append(&mut l); d.into_par_iter().for_each(|x|w(x,o)); } args.iter().for_each(|a|w(a.into(),&o)); o.into_inner().unwrap()};
    println!("names {}",names.len()); let t0=Instant::now(); let ix=build(&names,&t);
    println!("build {:?}  index MB {:.1}",t0.elapsed(),(ix.text.len()*2+ix.off.len()*20) as f64/1e6);
    for s in ["z","zy","huace","hcbs","chongq","xmjh","report","config","libx","画册","lvse","zhaiyaoxm","qqqq"]{
        let q=query(s,&t); let mut ts=vec![]; let mut res=(0,0,0,0);
        for _ in 0..20{ let t0=Instant::now();
            let c=(0..names.len()).into_par_iter().with_min_len(16384).fold(||(0usize,0usize,0usize),|mut a,i|{ if ix.any[i]&q.any!=q.any||ix.start[i]&q.first!=q.first{return a} a.2+=1; let n=&ix.text[ix.off[i] as usize..ix.off[i+1] as usize]; match matches(n,&q,&t){2=>a.0+=1,1=>a.1+=1,_=>{}} a}).reduce(||(0,0,0),|a,b|(a.0+b.0,a.1+b.1,a.2+b.2));
            let e=t0.elapsed().as_secs_f64()*1e3; ts.push(e); res=(c.0,c.1,c.2,0); }
        let mut tk=vec![]; for _ in 0..20{let a=Instant::now(); std::hint::black_box(top(&ix,&q,&t,200)); tk.push(a.elapsed().as_secs_f64()*1e3);} tk.sort_by(|a,b|a.total_cmp(b)); print!("[ranked top 200 incl. fuzzy p50 {:.2} p95 {:.2}] ",tk[10],tk[18]);
        let t1=Instant::now(); let f=(0..names.len()).into_par_iter().with_min_len(16384).filter(|&i| ix.any[i]&q.any==q.any && fuzzy(&ix.text[ix.off[i] as usize..ix.off[i+1] as usize],&q,&t)).count(); let fz=t1.elapsed().as_secs_f64()*1e3;
        ts.sort_by(|a,b|a.total_cmp(b));
        println!("{s:>10}: p50 {:.2} ms p95 {:.2} ms | prefix {} inside {} candidates {} | fuzzy {} in {:.2} ms",ts[10],ts[18],res.0,res.1,res.2,f,fz);
    }
}
