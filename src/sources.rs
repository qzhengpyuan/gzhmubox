//! 校内信息源定义：站点清单与列表页地址。
//!
//! 所有子站都是同一套 CMS，但【首页】只有标题没有日期，
//! 【分类列表页】才带日期。因此这里一律配置分类页。
//!
//! 地址经逐一实测确认（2026-11）。

#[derive(Debug, Clone, Copy)]
pub struct Site {
    /// 短标识，用于数据库与命令行
    pub key: &'static str,
    /// 显示名
    pub name: &'static str,
    /// 站点根地址
    pub base: &'static str,
    /// 分类列表页（相对基准地址）
    pub lists: &'static [&'static str],
}

macro_rules! site {
    ($k:expr, $n:expr, $b:expr, [$( $l:expr ),* $(,)?]) => {
        Site { key: $k, name: $n, base: $b, lists: &[$( $l ),*] }
    };
}

pub const SITES: &[Site] = &[
    site!("www", "学校官网", "https://www.gzhmu.edu.cn", ["/index/tzgg/gg.htm"]),
    site!("jwc", "教务处", "https://jwc.gzhmu.edu.cn", [
        "/jwgl/jwtz.htm",     // 教务通知
        "/xjkw/ksap.htm",     // 考试安排
        "/xjkw/xjtz.htm",     // 学籍通知
        "/xjkw/zxzk.htm",     // 重修重考
        "/xjkw/sljyyks.htm",  // 四六级
    ]),
    site!("yjs", "研究生院", "https://yjs.gzhmu.edu.cn", [
        "/zsgz.htm",     // 招生工作
        "/pyyjx.htm",    // 培养与教学
        "/xwgz.htm",     // 学位工作
        "/jygz.htm",     // 就业工作
    ]),
    site!("xsc", "学生工作部", "https://xsc.gzhmu.edu.cn", ["/index/tzgg.htm"]),
    site!("kyc", "科研处", "https://kyc.gzhmu.edu.cn", [
        "/glbf/kypt.htm",   // 科研平台
        "/glbf/cgjzh.htm",  // 成果转化
    ]),
    site!("news", "新闻网", "https://news.gzhmu.edu.cn", ["/"]),
    site!("zs", "本科招生网", "https://zs.gzhmu.edu.cn", ["/bkzn/zsdt.htm"]),
    site!("hlxy", "护理学院", "https://hlxy.gzhmu.edu.cn", ["/"]),
    site!("yxy", "药学院", "https://yxy.gzhmu.edu.cn", [
        "/index/xydt1.htm",   // 学院动态
        "/jxyj/jxxx1.htm",    // 教学研究
        "/kxyj/kyxx1.htm",    // 科研信息
    ]),
    // ---- 第二批：政务与院系（2026-11 实测均有日期） ----
    site!("rsc", "人事处", "https://rsc.gzhmu.edu.cn", [
        "/index/tzxx.htm",  // 通知信息
        "/index/zpgs.htm",  // 招聘公示
    ]),
    site!("cgzx", "招投标", "https://cgzx.gzhmu.edu.cn", ["/"]),
    site!("jxjy", "继续教育学院", "https://jxjy.gzhmu.edu.cn", ["/"]),
    site!("jcxy", "基础医学院", "https://jcxy.gzhmu.edu.cn", [
        "/yjsjy/jytz.htm",  // 研究生教育通知
        "/kxyj/kytz.htm",   // 科研通知
        "/jxgl/jytz.htm",   // 教学管理通知
    ]),
    site!("ggwsxy", "公共卫生学院", "https://ggwsxy.gzhmu.edu.cn", [
        "/yjsjy2/tzgg.htm",  // 研究生教育通知
        "/xsgz2/xsbtz.htm",  // 学生工作通知
    ]),
    site!("wsgl", "卫生管理学院", "https://wsgl.gzhmu.edu.cn", [
        "/xsyj/kydt.htm",  // 科研动态
        "/",
    ]),
    site!("bme", "生物医学工程学院", "https://bme.gzhmu.edu.cn", [
        "/kxyj/kydt.htm",  // 科研动态
        "/",
    ]),
    site!("sky", "联合生命科学学院", "https://sky.gzhmu.edu.cn", [
        "/index/tzgg1.htm",  // 通知公告
        "/index/xydt.htm",   // 学院动态
    ]),
    // ---- 第三批：国际交流、校友基金、成果转化（2026-11 实测带日期） ----
    site!("fao", "国际交流处", "https://fao.gzhmu.edu.cn", ["/lxgy/zsjz.htm"]),
    site!("alumni", "校友会与基金会", "https://alumni.gzhmu.edu.cn", ["/jjh.htm"]),
    // 后勤服务指南：交通车班次、医保、报销、医务室，都是学生真会查的
    site!("hqc", "后勤校产管理处", "https://hqc.gzhmu.edu.cn", [
        "/fwdt/fwzn.htm",
    ]),
    site!("gyzc", "资产经营与成果转化", "https://gyzc.gzhmu.edu.cn", [
        "/kjcg/cgzyzh.htm",  // 成果转化
        "/kjcg/kjdt.htm",    // 科技动态
        "/fxljy/bmzx.htm",   // 非学历教育报名
        "/fxljy/xmjs.htm",   // 非学历教育项目
    ]),
];

pub fn all_sites() -> &'static [Site] {
    SITES
}

pub fn find_site(key: &str) -> Option<&'static Site> {
    SITES.iter().find(|s| s.key == key || s.name == key)
}

/// 由 key 取显示名；未知站点原样返回 key。
pub fn site_name(key: &str) -> &str {
    match find_site(key) {
        Some(s) => s.name,
        None => key,
    }
}
