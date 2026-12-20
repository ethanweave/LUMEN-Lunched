import type { CSSProperties } from "react";
import {
  FileJson,
  FolderOpen,
  FolderPlus,
  HardDrive,
  Pencil,
  Plus,
  Puzzle,
  Trash2,
} from "lucide-react";
import {
  formatJava,
  formatMemory,
  formatModLoader,
  formatModLoaderVersion,
  formatUpdatedAt,
} from "../instancePresentation";
import type { Instance } from "../types";
import { InnerHeader } from "./InnerHeader";

interface InstancesViewProps {
  instances: Instance[];
  selectedId: string | null;
  onSelect: (id: string) => void;
  onCreate: () => void;
  onEdit: (instance: Instance) => void;
  onDelete: (instance: Instance) => void;
}

export function InstancesView({
  instances,
  selectedId,
  onSelect,
  onCreate,
  onEdit,
  onDelete,
}: InstancesViewProps) {
  return (
    <section className="view-scroll relative z-20 h-full overflow-y-auto px-10 pt-8 2xl:px-12 2xl:pt-10">
      <InnerHeader
        eyebrow="WORLD LIBRARY / LOCAL INSTANCES"
        title="你的世界，井然有序。"
        description="独立游戏目录、Minecraft 版本、内存与 Java 配置；所有更改即时写入 instance.json 并在重启后保留。"
        action={
          <button
            type="button"
            onClick={onCreate}
            className="flex h-11 items-center gap-2 rounded-[15px] border border-white/12 bg-[#b5ff7f]/10 px-4 text-[11px] font-semibold text-[#ddffbc] backdrop-blur-xl transition hover:border-[#c8ff9c]/28 hover:bg-[#b5ff7f]/16 hover:text-white"
          >
            <Plus size={15} strokeWidth={2.1} />
            新建实例
          </button>
        }
      />

      <div className="view-enter mt-8 flex items-center justify-between">
        <div className="flex items-center gap-2 text-[10px] text-white/42">
          <span className="rounded-full border border-white/9 bg-white/[0.045] px-3 py-1.5 font-semibold text-white/62 backdrop-blur-xl">
            全部实例
          </span>
          <span className="rounded-full border border-transparent px-2 py-1.5">
            {instances.length} 个本地实例
          </span>
          <span className="size-0.5 rounded-full bg-white/22" />
          <span>最近更新优先</span>
        </div>
        <div className="hidden items-center gap-4 text-[10px] text-white/34 xl:flex">
          <span className="flex items-center gap-1.5">
            <HardDrive size={12} />
            每个实例独立目录
          </span>
          <span className="flex items-center gap-1.5">
            <FileJson size={12} />
            配置本地持久化
          </span>
        </div>
      </div>

      {instances.length === 0 ? (
        <div className="view-card-enter mt-4 flex min-h-[360px] flex-col items-center justify-center rounded-[27px] border border-dashed border-white/13 bg-[#07120f]/58 px-8 text-center shadow-[0_24px_70px_rgba(0,0,0,.25)] backdrop-blur-2xl">
          <span className="grid size-16 place-items-center rounded-[22px] border border-[#b8ff80]/16 bg-[#b8ff80]/8 text-[#cfff9e]">
            <FolderPlus size={26} strokeWidth={1.65} />
          </span>
          <h3 className="mt-5 text-[22px] font-semibold tracking-[-0.03em] text-white">
            还没有本地实例
          </h3>
          <p className="mt-2 max-w-[390px] text-[11px] leading-5 text-white/42">
            创建第一个世界，设置 Minecraft 版本、内存和 Java 路径。
            LUMEN 会为它准备独立目录和 instance.json 配置文件。
          </p>
          <button
            type="button"
            onClick={onCreate}
            className="mt-5 flex h-11 items-center gap-2 rounded-[15px] bg-[#b8ff80] px-5 text-[11px] font-bold text-[#0a1b13] shadow-[0_12px_28px_rgba(150,240,110,.16)] transition hover:-translate-y-0.5 hover:bg-[#c9ff98]"
          >
            <Plus size={15} strokeWidth={2.2} />
            创建第一个实例
          </button>
        </div>
      ) : (
        <>
          <div className="instance-grid mt-4 grid grid-cols-3 gap-4">
            {instances.map((instance, index) => {
              const selected = instance.id === selectedId;
              return (
                <article
                  key={instance.id}
                  role="button"
                  tabIndex={0}
                  aria-label={`选择实例 ${instance.name}`}
                  aria-current={selected ? "true" : undefined}
                  onClick={() => onSelect(instance.id)}
                  onKeyDown={(event) => {
                    if (event.target !== event.currentTarget) return;
                    if (event.key === "Enter" || event.key === " ") {
                      event.preventDefault();
                      onSelect(instance.id);
                    }
                  }}
                  className={`instance-card view-card-enter group relative h-[342px] cursor-pointer overflow-hidden rounded-[26px] border bg-[#0b1613] shadow-[0_25px_70px_rgba(0,0,0,.34)] outline-none transition duration-500 hover:-translate-y-1 focus-visible:ring-2 focus-visible:ring-[#b8ff80]/70 ${
                    selected
                      ? "border-[#c5ff91]/48 shadow-[0_28px_80px_rgba(0,0,0,.4),0_0_0_1px_rgba(182,255,127,.16),0_0_50px_rgba(145,238,112,.08)]"
                      : "border-white/10 hover:border-white/22"
                  }`}
                  style={{
                    animationDelay: `${Math.min(index, 5) * 65}ms`,
                    "--instance-accent": instance.accent,
                  } as CSSProperties}
                >
                  <img
                    src={instance.art}
                    alt=""
                    draggable={false}
                    className="absolute inset-0 size-full object-cover transition duration-[900ms] ease-out group-hover:scale-[1.055]"
                  />
                  <div className="absolute inset-0 bg-gradient-to-t from-[#06100d] via-[#06100d]/24 to-black/26" />
                  <div className="absolute inset-0 bg-gradient-to-r from-[#07110e]/42 via-transparent to-transparent" />
                  <div
                    className="absolute inset-x-0 bottom-0 h-2/3 opacity-35 transition duration-500 group-hover:opacity-50"
                    style={{
                      background: `linear-gradient(to top, ${instance.accent}24, transparent 70%)`,
                    }}
                  />

                  <div className="relative z-10 flex h-full flex-col justify-between p-5">
                    <div className="flex items-start justify-between gap-3">
                      <div className="flex items-center gap-2">
                        <span className="rounded-full border border-white/14 bg-black/28 px-2.5 py-1.5 font-display text-[8px] font-bold tracking-[0.12em] text-white/82 backdrop-blur-xl">
                          {instance.minecraftVersion}
                        </span>
                        {instance.modLoader !== "vanilla" ? (
                          <span
                            className="flex items-center gap-1 rounded-full border border-[#c5ff91]/18 bg-[#0a1a13]/72 px-2.5 py-1.5 text-[9px] font-semibold text-[#d3ffa3] backdrop-blur-xl"
                            title={formatModLoaderVersion(
                              instance.modLoader,
                              instance.modLoaderVersion,
                            )}
                          >
                            <Puzzle size={10} />
                            {formatModLoader(instance.modLoader)}
                            {instance.modLoaderVersion ? (
                              <span className="font-display text-[8px] opacity-72">
                                {instance.modLoaderVersion}
                              </span>
                            ) : (
                              <span className="text-[8px] opacity-60">待安装</span>
                            )}
                          </span>
                        ) : (
                          <span className="rounded-full border border-white/10 bg-black/22 px-2.5 py-1.5 text-[9px] font-semibold text-white/64 backdrop-blur-xl">
                            {formatMemory(instance.memoryMb)}
                          </span>
                        )}
                      </div>
                      {selected ? (
                        <span className="flex items-center gap-1.5 rounded-full border border-[#c5ff91]/22 bg-[#0a1a13]/72 px-2.5 py-1.5 text-[9px] font-semibold text-[#d3ffa3] backdrop-blur-xl">
                          <span className="size-1.5 rounded-full bg-[#baff83] shadow-[0_0_9px_#baff83]" />
                          当前实例
                        </span>
                      ) : (
                        <span className="rounded-full border border-white/9 bg-black/20 px-2.5 py-1.5 text-[9px] text-white/52 backdrop-blur-xl">
                          {formatUpdatedAt(instance.updatedAt)}
                        </span>
                      )}
                    </div>

                    <div>
                      <div className="mb-2.5 flex items-center gap-2">
                        <span
                          className="h-px w-5"
                          style={{ backgroundColor: instance.accent }}
                        />
                        <span className="truncate font-display text-[8px] font-bold tracking-[0.2em] text-white/48">
                          {instance.englishName}
                        </span>
                      </div>
                      <div className="flex items-end justify-between gap-3">
                        <div className="min-w-0 flex-1">
                          <h3 className="truncate text-[25px] leading-none font-semibold tracking-[-0.035em] text-white">
                            {instance.name}
                          </h3>
                          <p className="mt-2.5 line-clamp-2 max-w-[280px] text-[10px] leading-[1.7] text-white/52">
                            {instance.tagline}
                          </p>
                        </div>
                        <div className="flex shrink-0 translate-y-1 items-center gap-2 opacity-85 transition duration-300 group-hover:translate-y-0 group-hover:opacity-100">
                          <button
                            type="button"
                            aria-label={`编辑实例 ${instance.name}`}
                            title="重命名与配置"
                            onClick={(event) => {
                              event.stopPropagation();
                              onEdit(instance);
                            }}
                            className="grid size-10 place-items-center rounded-[14px] border border-white/12 bg-white/[0.075] text-white/78 backdrop-blur-xl transition hover:border-[#c6ff91]/28 hover:bg-[#b5ff7f]/14 hover:text-[#dcffb9]"
                          >
                            <Pencil size={15} strokeWidth={1.85} />
                          </button>
                          <button
                            type="button"
                            aria-label={`删除实例 ${instance.name}`}
                            title="删除实例"
                            onClick={(event) => {
                              event.stopPropagation();
                              onDelete(instance);
                            }}
                            className="grid size-10 place-items-center rounded-[14px] border border-white/12 bg-white/[0.075] text-white/58 backdrop-blur-xl transition hover:border-[#ff9a8c]/24 hover:bg-[#f08375]/16 hover:text-[#ffc0b6]"
                          >
                            <Trash2 size={15} strokeWidth={1.8} />
                          </button>
                        </div>
                      </div>

                      <div className="mt-4 flex items-center gap-2.5 border-t border-white/11 pt-3 text-[9px] text-white/40">
                        <span className="shrink-0">{formatMemory(instance.memoryMb)} 内存</span>
                        <span className="size-0.5 shrink-0 rounded-full bg-white/22" />
                        <span className="min-w-0 flex-1 truncate" title={instance.javaPath || "留空时自动检测"}>
                          {formatJava(instance.javaPath)}
                        </span>
                        <span className="ml-auto flex shrink-0 items-center gap-1 font-display font-bold tracking-[0.04em] text-white/42">
                          <FileJson size={10} />
                          instance.json
                        </span>
                      </div>
                    </div>
                  </div>
                </article>
              );
            })}
          </div>

          <button
            type="button"
            onClick={onCreate}
            className="view-card-enter group mt-4 flex w-full items-center gap-4 rounded-[22px] border border-dashed border-white/12 bg-black/14 px-5 py-4 text-left backdrop-blur-xl transition hover:border-[#b8ff80]/28 hover:bg-[#b8ff80]/[0.035]"
            style={{ animationDelay: `${Math.min(instances.length, 6) * 55}ms` }}
          >
            <span className="grid size-11 place-items-center rounded-[15px] border border-white/9 bg-white/[0.045] text-white/52 transition group-hover:border-[#b8ff80]/20 group-hover:bg-[#b8ff80]/10 group-hover:text-[#cfff9e]">
              <Plus size={18} strokeWidth={1.8} />
            </span>
            <span className="min-w-0 flex-1">
              <strong className="block text-[12px] font-semibold text-white/82">
                创建下一个世界
              </strong>
              <span className="mt-1 block text-[10px] text-white/38">
                设置 Minecraft 版本、内存与 Java 路径，并生成独立游戏目录
              </span>
            </span>
            <span className="flex items-center gap-1.5 rounded-full border border-[#c8fb98]/12 bg-[#a8f57a]/[0.055] px-3 py-1.5 text-[9px] font-semibold text-[#ceff9d]/78 transition group-hover:border-[#c8fb98]/24 group-hover:bg-[#a8f57a]/10">
              <FolderOpen size={11} />
              立即创建
            </span>
          </button>
        </>
      )}
    </section>
  );
}
