import { useMemo, useState } from "react";
import {
  ArrowUpRight,
  Bookmark,
  Check,
  Download,
  Search,
  Star,
} from "lucide-react";
import { downloadCategories, downloadItems } from "../data";
import type { DownloadItem } from "../types";
import { DownloadModeSwitch } from "./DownloadModeSwitch";
import { InnerHeader } from "./InnerHeader";

interface DownloadsViewProps {
  onNotify: (message: string, detail?: string) => void;
  onSwitchToVanilla: () => void;
}

const allCategories = ["全部", ...downloadCategories];

export function CuratedDownloadsView({
  onNotify,
  onSwitchToVanilla,
}: DownloadsViewProps) {
  const [category, setCategory] = useState("整合包");
  const [query, setQuery] = useState("");
  const [saved, setSaved] = useState<string[]>([]);

  const visibleItems = useMemo(() => {
    const normalizedQuery = query.trim().toLowerCase();
    return downloadItems.filter((item) => {
      const inCategory = category === "全部" || item.category === category;
      const matchesQuery =
        !normalizedQuery ||
        [item.title, item.author, item.summary, item.category]
          .join(" ")
          .toLowerCase()
          .includes(normalizedQuery);
      return inCategory && matchesQuery;
    });
  }, [category, query]);

  function toggleSaved(item: DownloadItem) {
    setSaved((previous) =>
      previous.includes(item.id)
        ? previous.filter((id) => id !== item.id)
        : [...previous, item.id],
    );
    onNotify(
      saved.includes(item.id) ? `已从愿望单移除「${item.title}」` : `已收藏「${item.title}」`,
      saved.includes(item.id)
        ? undefined
        : "真实 Modrinth 内容请前往「整合包」或「模组」页面下载",
    );
  }

  return (
    <section className="view-scroll relative z-20 h-full overflow-y-auto px-10 pt-8 2xl:px-12 2xl:pt-10">
      <InnerHeader
        eyebrow="DISCOVER / CURATED FOR YOUR NEXT WORLD"
        title="好故事，从选对世界开始。"
        description="精选整合包、模组与视觉内容，按你的节奏探索。此处为编辑精选预览，真实 Modrinth 下载请前往「整合包」或「模组」。"
        action={
          <div className="flex items-center gap-2">
            <DownloadModeSwitch
              mode="curated"
              onChange={(mode) => mode === "vanilla" && onSwitchToVanilla()}
            />
            <label className="group flex h-11 w-[200px] items-center gap-2.5 rounded-[15px] border border-white/11 bg-black/20 px-3.5 backdrop-blur-xl transition focus-within:border-[#b8ff80]/36 focus-within:bg-black/32">
              <Search size={15} className="shrink-0 text-white/38 group-focus-within:text-[#cbff9b]" />
              <input
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                placeholder="搜索内容或作者…"
                aria-label="搜索下载内容"
                className="min-w-0 flex-1 bg-transparent text-[11px] text-white outline-none placeholder:text-white/32"
              />
              {query && (
                <button
                  type="button"
                  aria-label="清空搜索"
                  onClick={() => setQuery("")}
                  className="text-[9px] text-white/38 transition hover:text-white"
                >
                  清空
                </button>
              )}
            </label>
          </div>
        }
      />

      <article className="download-feature view-enter group relative mt-8 h-[202px] overflow-hidden rounded-[27px] border border-white/12 bg-[#0a1613] shadow-[0_26px_80px_rgba(0,0,0,.34)]">
        <img
          src="/art/frostspine.jpg"
          alt=""
          className="absolute inset-0 size-full object-cover object-center transition duration-[1200ms] group-hover:scale-[1.035]"
        />
        <div className="absolute inset-0 bg-gradient-to-r from-[#06100e]/92 via-[#06100e]/56 to-black/8" />
        <div className="absolute inset-0 bg-gradient-to-t from-[#06100e]/54 via-transparent to-black/12" />

        <div className="relative z-10 flex h-full items-center justify-between gap-6 p-6 2xl:p-7">
          <div className="max-w-[520px]">
            <div className="flex items-center gap-2 text-[9px] font-bold tracking-[0.18em] text-[#b9f3ff]/82">
              <span className="rounded-full border border-[#9eeaff]/18 bg-[#83e9f4]/10 px-2.5 py-1 text-[#c4f3ff]">
                编辑精选
              </span>
              WEEK 51 · WINTER TRAIL
            </div>
            <h3 className="mt-3 text-[27px] leading-[1.15] font-semibold tracking-[-0.035em] text-white 2xl:text-[31px]">
              向北，去极光落下的地方。
            </h3>
            <p className="mt-2.5 max-w-[430px] text-[10px] leading-[1.75] text-white/52">
              Northbound 把冬夜、灯塔与漫长的雪原公路装进一场克制的生存远征，适合戴上耳机慢慢走完。
            </p>
            <div className="mt-4 flex items-center gap-4 text-[9px] text-white/44">
              <span className="flex items-center gap-1.5 font-semibold text-white/76">
                <Download size={11} />
                86k
              </span>
              <span className="flex items-center gap-1.5">
                <Star size={11} className="fill-[#ffcf81] text-[#ffcf81]" />
                4.8 / 5
              </span>
              <span>1.21.4 · NeoForge</span>
            </div>
          </div>

          <div className="flex shrink-0 flex-col items-end gap-3">
            <button
              type="button"
              onClick={() =>
                onNotify(
                  "Northbound 已加入愿望单",
                  "请前往「整合包」页面搜索并安装真实内容",
                )
              }
              className="flex h-11 items-center gap-2 rounded-[15px] bg-[#c8ff96] px-4 text-[11px] font-bold text-[#0b1a14] shadow-[0_14px_32px_rgba(0,0,0,.24)] transition hover:-translate-y-0.5 hover:bg-white"
            >
              <Bookmark size={14} />
              加入愿望单
              <ArrowUpRight size={13} />
            </button>
            <span className="flex items-center gap-1.5 pr-1 text-[9px] text-white/42">
              <span className="size-1.5 rounded-full bg-[#96eaff] shadow-[0_0_10px_#96eaff]" />
              由 Frostline 制作
            </span>
          </div>
        </div>
      </article>

      <div className="view-enter mt-6 flex items-center justify-between gap-4">
        <div className="flex items-center gap-1.5 rounded-[16px] border border-white/9 bg-black/20 p-1 backdrop-blur-xl">
          {allCategories.map((item) => (
            <button
              key={item}
              type="button"
              onClick={() => setCategory(item)}
              className={`rounded-[12px] px-3.5 py-2 text-[10px] font-semibold transition ${
                category === item
                  ? "bg-white/[0.1] text-white shadow-[inset_0_0_0_1px_rgba(255,255,255,.09)]"
                  : "text-white/42 hover:bg-white/[0.04] hover:text-white/78"
              }`}
            >
              {item}
            </button>
          ))}
        </div>
        <span className="text-[9px] tracking-[0.04em] text-white/32">
          {visibleItems.length} 个精选内容
        </span>
      </div>

      {visibleItems.length > 0 ? (
        <div className="download-grid mt-4 grid grid-cols-3 gap-4 pb-36">
          {visibleItems.map((item, index) => {
            const isSaved = saved.includes(item.id);
            return (
              <article
                key={item.id}
                className="download-card view-card-enter group relative overflow-hidden rounded-[23px] border border-white/10 bg-[#091511]/78 p-2.5 shadow-[0_22px_60px_rgba(0,0,0,.28)] backdrop-blur-2xl transition duration-500 hover:-translate-y-1 hover:border-white/22"
                style={{ animationDelay: `${index * 55}ms` }}
              >
                <div className="relative h-[118px] overflow-hidden rounded-[17px] bg-[#11231d]">
                  <img
                    src={item.art}
                    alt=""
                    className="size-full object-cover transition duration-700 group-hover:scale-[1.06]"
                  />
                  <div className="absolute inset-0 bg-gradient-to-t from-[#07110e]/72 via-transparent to-black/12" />
                  <span
                    className="absolute top-2.5 left-2.5 rounded-full border border-white/12 bg-black/32 px-2.5 py-1 text-[8px] font-semibold text-white/82 backdrop-blur-xl"
                  >
                    {item.category}
                  </span>
                  {item.badge && (
                    <span
                      className="absolute right-2.5 bottom-2.5 rounded-full px-2.5 py-1 text-[8px] font-bold text-[#09140f] shadow-[0_8px_20px_rgba(0,0,0,.22)]"
                      style={{ backgroundColor: item.accent }}
                    >
                      {item.badge}
                    </span>
                  )}
                </div>

                <div className="px-2 pt-3.5 pb-2">
                  <div className="flex items-start justify-between gap-3">
                    <div className="min-w-0">
                      <h3 className="truncate text-[15px] font-semibold tracking-[-0.015em] text-white/94">
                        {item.title}
                      </h3>
                      <p className="mt-1 text-[9px] text-white/38">
                        by {item.author} · {item.version}
                      </p>
                    </div>
                    <button
                      type="button"
                      aria-label={isSaved ? `取消收藏 ${item.title}` : `收藏 ${item.title}`}
                      onClick={() => toggleSaved(item)}
                      className={`grid size-9 shrink-0 place-items-center rounded-[12px] border transition ${
                        isSaved
                          ? "border-[#b8ff80]/24 bg-[#b8ff80]/12 text-[#cfff9e]"
                          : "border-white/8 bg-white/[0.035] text-white/42 hover:border-white/16 hover:text-white"
                      }`}
                    >
                      {isSaved ? (
                        <Check size={15} strokeWidth={2.2} />
                      ) : (
                        <Bookmark size={14} strokeWidth={1.8} />
                      )}
                    </button>
                  </div>
                  <p className="mt-3 line-clamp-2 h-9 text-[10px] leading-[1.7] text-white/46">
                    {item.summary}
                  </p>
                  <div className="mt-3 flex items-center justify-between border-t border-white/[0.07] pt-3 text-[9px] text-white/38">
                    <span className="flex items-center gap-1.5">
                      <Download size={11} />
                      {item.downloads}
                    </span>
                    <span className="flex items-center gap-1.5">
                      <Star size={11} className="fill-[#ffce7c] text-[#ffce7c]" />
                      {item.rating}
                    </span>
                    <button
                      type="button"
                      onClick={() =>
                        onNotify(
                          `已选择「${item.title}」`,
                          "请前往「整合包」或「模组」页面搜索真实内容",
                        )
                      }
                      className="font-semibold text-[#c9fb98]/78 transition hover:text-[#dcffb7]"
                    >
                      查看详情 →
                    </button>
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      ) : (
        <div className="mt-4 flex h-[230px] flex-col items-center justify-center rounded-[23px] border border-dashed border-white/11 bg-black/16 text-center backdrop-blur-xl">
          <span className="grid size-12 place-items-center rounded-[17px] bg-white/[0.045] text-white/38">
            <Search size={19} />
          </span>
          <strong className="mt-3 text-[12px] font-semibold text-white/78">
            暂时没有找到相关内容
          </strong>
          <span className="mt-1 text-[10px] text-white/38">
            换一个关键词，或切换到其他分类看看
          </span>
          <button
            type="button"
            onClick={() => {
              setQuery("");
              setCategory("全部");
            }}
            className="mt-4 rounded-xl border border-white/10 bg-white/[0.05] px-3.5 py-2 text-[10px] text-white/68 transition hover:bg-white/[0.09] hover:text-white"
          >
            重置筛选
          </button>
        </div>
      )}
    </section>
  );
}
