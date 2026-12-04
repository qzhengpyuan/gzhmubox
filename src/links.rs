//! 学校各类网站的链接表（首页「校园 → 学校网站」用）。
//!
//! 与 `sources::SITES` 分工不同：SITES 是消息区爬虫清单（每个站点要配能出日期的分类页），
//! 这里只管「点开哪个网址」，所以教务系统、统一身份认证、WebVPN、各附属医院这些不进爬虫的站点也收。
//!
//! 来源：官网机构设置六页（党群 / 行政 / 教学 / 教辅 / 研究 / 附属医院）逐页取链接，
//! 外加各站实测（2026-12-03 校外直连逐条 curl：200/302 收录；403 是 WAF 拦 curl，浏览器可开，也收）。

/// 一个分组：分组名 + (显示名, 网址) 列表。
pub struct Group {
    pub name: &'static str,
    pub items: &'static [(&'static str, &'static str)],
}

macro_rules! group {
    ($n:expr, [$( ($name:expr, $url:expr) ),* $(,)?]) => {
        Group { name: $n, items: &[$( ($name, $url) ),*] }
    };
}

pub const GROUPS: &[Group] = &[
    group!("常用", [
        ("学校官网", "https://www.gzhmu.edu.cn/"),
        ("信息门户", "https://portal.gzhmu.edu.cn/"),
        ("教务系统", "https://jwgl.gzhmu.edu.cn/"),
        ("统一身份认证", "https://sso.gzhmu.edu.cn/"),
        ("自助服务（校园网 / 缴费）", "https://self.gzhmu.edu.cn/"),
        ("校外访问 WebVPN", "https://webvpn.gzhmu.edu.cn/"),
        ("广医邮箱", "http://mail.gzhmu.edu.cn/"),
        ("正版软件", "https://ms.gzhmu.edu.cn/"),
        ("图书馆", "https://lib.gzhmu.edu.cn/"),
        ("图书馆电子资源", "http://libsmart.gzhmu.edu.cn/app/scorpio-site/"),
        ("e学中心（超星）", "https://gzhmu.fanya.chaoxing.com/portal"),
        ("易班", "https://www.yiban.cn/school/index/id/18143"),
    ]),
    group!("教学", [
        ("教务处", "https://jwc.gzhmu.edu.cn/"),
        ("评估认证网", "https://jwc.gzhmu.edu.cn/pgrz/"),
        ("研究生院", "https://yjs.gzhmu.edu.cn/"),
        ("本科招生网", "https://zs.gzhmu.edu.cn/"),
        ("专业介绍", "https://majors.gzhmu.edu.cn/"),
        ("就业指导中心", "https://jyw.gzhmu.edu.cn/"),
        ("继续教育学院", "https://jxjy.gzhmu.edu.cn/"),
        ("国际教育学院", "https://fao.gzhmu.edu.cn/"),
        ("非学历教育", "https://gyzc.gzhmu.edu.cn/"),
        ("教师教学发展中心", "https://jfzx.gzhmu.edu.cn/"),
        ("课程思政教学研究中心", "https://kcsz.gzhmu.edu.cn/"),
        ("教学名师网", "https://jxms.gzhmu.edu.cn/"),
        ("基础医学实验教学中心", "https://syjxzx.gzhmu.edu.cn/"),
        ("临床技能实验中心", "https://jnzx.gzhmu.edu.cn/"),
        ("实践教学中心（创新创业学院）", "https://sjjxzx.gzhmu.edu.cn/"),
        ("护理虚拟教学中心", "https://v-nurse.gzhmu.edu.cn/"),
        ("本科教学评估", "https://bkpg.gzhmu.edu.cn/"),
    ]),
    group!("院系", [
        ("基础医学院", "https://jcxy.gzhmu.edu.cn/"),
        ("公共卫生学院", "https://ggwsxy.gzhmu.edu.cn/"),
        ("药学院", "https://yxy.gzhmu.edu.cn/"),
        ("护理学院", "https://hlxy.gzhmu.edu.cn/"),
        ("卫生管理学院", "https://wsgl.gzhmu.edu.cn/"),
        ("生物医学工程学院", "https://bme.gzhmu.edu.cn/"),
        ("金域检验学院", "https://jinyu.gzhmu.edu.cn/"),
        ("马克思主义学院", "https://mks.gzhmu.edu.cn/"),
        ("外语部", "https://dfl.gzhmu.edu.cn/"),
        ("体育部", "https://tiyu.gzhmu.edu.cn/"),
        ("联合生命科学学院", "https://sky.gzhmu.edu.cn/"),
    ]),
    group!("科研", [
        ("科研处", "https://kyc.gzhmu.edu.cn/"),
        ("科研实验中心", "https://kysyzx.gzhmu.edu.cn/"),
        ("实验动物中心", "https://sydwzx.gzhmu.edu.cn/"),
        ("大型仪器共享平台", "https://lims.gzhmu.edu.cn/client"),
        ("广州霍夫曼免疫研究所", "https://sfhi.gzhmu.edu.cn/"),
        ("呼吸疾病全国重点实验室", "http://www.sklrd.cn/"),
        ("杂志社", "https://zzs.gzhmu.edu.cn/"),
        ("学报投稿（知网）", "https://gzxi.cbpt.cnki.net/portal"),
    ]),
    group!("党政与校务", [
        ("党委办公室", "https://xb.gzhmu.edu.cn/index.htm"),
        ("组织部", "https://zzb.gzhmu.edu.cn/"),
        ("宣传部", "https://xcb.gzhmu.edu.cn/"),
        ("统战部", "https://tzb.gzhmu.edu.cn/"),
        ("纪委", "https://jjjc.gzhmu.edu.cn/"),
        ("工会", "https://gh.gzhmu.edu.cn/"),
        ("团委", "https://tw.gzhmu.edu.cn/"),
        ("人事处", "https://rsc.gzhmu.edu.cn/"),
        ("财务处", "https://cwc.gzhmu.edu.cn/"),
        ("审计处", "https://sjc.gzhmu.edu.cn/"),
        ("发展规划处", "https://dev.gzhmu.edu.cn/"),
        ("医院管理处", "https://ygc.gzhmu.edu.cn/"),
        ("学生工作处", "https://xsc.gzhmu.edu.cn/"),
        ("保卫处", "https://bwc.gzhmu.edu.cn/"),
        ("后勤校产管理处", "https://hqc.gzhmu.edu.cn/"),
        ("离退休人员管理处", "https://ltc.gzhmu.edu.cn/"),
        ("招标采购", "https://cgzx.gzhmu.edu.cn/"),
        ("人才招聘", "https://zpxt.gzhmu.edu.cn/"),
        ("校友会与基金会", "https://alumni.gzhmu.edu.cn/"),
        ("校史档案", "https://das.gzhmu.edu.cn/"),
        ("校长信箱", "https://president.gzhmu.edu.cn/"),
        ("信息公开", "https://xxgk.gzhmu.edu.cn/"),
        ("学风建设", "https://xfjs.gzhmu.edu.cn/"),
        ("遗体捐献纪念", "https://ytjx.gzhmu.edu.cn/"),
    ]),
    group!("新闻与信息", [
        ("新闻网", "https://news.gzhmu.edu.cn/"),
        ("英文站", "https://en.gzhmu.edu.cn/"),
        ("南山学者（师资队伍）", "https://nsxz.gzhmu.edu.cn/"),
        ("信息与现代教育技术中心", "https://xxzx.gzhmu.edu.cn/"),
    ]),
    group!("附属医院", [
        ("附属第一医院", "https://www.gyfyyy.cn/"),
        ("附属第二医院", "http://www.gyey.com/"),
        ("附属第三医院", "https://www.gy3y.cn/"),
        ("附属第四医院", "https://www.gydfsy.com/"),
        ("附属第五医院", "https://www.gywyyy.cn/home.html/"),
        ("附属肿瘤医院", "https://www.gzcancer.com/"),
        ("附属口腔医院", "http://www.gykqyy.com/"),
        ("附属清远医院", "https://www.gyqyyy.cn/"),
        ("附属脑科医院", "http://www.gzbrain.cn/"),
        ("附属中医医院", "https://www.gzszyy.com/"),
        ("附属妇女儿童医疗中心", "http://www.gzfezx.com/"),
        ("附属市八医院", "https://www.gz8h.com.cn/"),
        ("附属市十二人民医院", "https://www.gz12hospital.cn/index.html"),
        ("附属惠州医院", "https://www.hzdsrmyy.com/"),
        ("附属番禺中心医院", "https://www.pyhospital.com.cn/"),
    ]),
];

/// 全部链接条数（单测与界面提示用）。
pub fn count() -> usize {
    GROUPS.iter().map(|g| g.items.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_are_non_empty_and_urls_unique() {
        assert!(!GROUPS.is_empty());
        for g in GROUPS {
            assert!(!g.items.is_empty(), "分组 {} 是空的", g.name);
            for (name, url) in g.items {
                assert!(!name.is_empty() && url.starts_with("http"), "{} 的地址不对：{}", g.name, url);
            }
        }
        // 同一个地址只出现一次，否则界面里会看到两条一模一样的按钮。
        let mut seen = std::collections::HashSet::new();
        for g in GROUPS {
            for (_, url) in g.items {
                assert!(seen.insert(*url), "重复链接：{}", url);
            }
        }
    }
}
