import { useMemo, useState } from "react";
import {
  Boxes,
  LoaderCircle,
  Pencil,
  Play,
  Plus,
  Search,
  Trash2,
  X,
} from "lucide-react";
import {
  formatJava,
  formatMemory,
  formatModLoader,
  formatModLoaderVersion,
  formatUpdatedAt,
} from "../instancePresentation";
import type { Instance, ModLoader } from "../types";
import { InnerHeader } from "./InnerHeader";

interface InstancesViewProps {
  instances: Instance[];
  selectedId: string | null;
  runningInstanceId: string | null;
  pendingLaunchInstanceId: string | null;
  onSelect: (id: string) => void;
  onLaunch: (instance: Instance) => void;
  onCreate: () => void;
  onEdit: (instance: Instance) => void;
  onDelete: (instance: Instance) => void;
}

type LoaderFilter = "all" | ModLoader;
type SortOrder = "updated" | "name" | "version";

function compareVersions(left: string, right: string) {
  return left.localeCompare(right, undefined, { numeric: true });
}

export function InstancesView({
  instances,
  selectedId,
  runningInstanceId,
  pendingLaunchInstanceId,
  onSelect,
  onLaunch,
  onCreate,
  onEdit,
  onDelete,
}: InstancesViewProps) {
  const [query, setQuery] = useState("");
  const [loaderFilter, setLoaderFilter] = useState<LoaderFilter>("all");
  const [versionFilter, setVersionFilter] = useState("all");
  const [sortOrder, setSortOrder] = useState<SortOrder>("updated");

  const versions = useMemo(
    () =>
      [...new Set(instances.map((instance) => instance.minecraftVersion))].sort(
        compareVersions,
      ),
    [instances],
  );

  const visibleInstances = useMemo(() => {
    const normalizedQuery = query.trim().toLocaleLowerCase("zh-CN");
    const filtered = instances.filter((instance) => {
      const matchesQuery =
        !normalizedQuery ||
        [
          instance.name,
          instance.minecraftVersion,
          formatModLoader(instance.modLoader),
          instance.javaPath,
        ].some((value) =>
          value.toLocaleLowerCase("zh-CN").includes(normalizedQuery),
        );
      const matchesLoader =
        loaderFilter === "all" || instance.modLoader === loaderFilter;
      const matchesVersion =
        versionFilter === "all" ||
        instance.minecraftVersion === versionFilter;
      return matchesQuery && matchesLoader && matchesVersion;
    });

    return filtered.sort((left, right) => {
      if (sortOrder === "name") {
        return left.name.localeCompare(right.name, "zh-CN", { numeric: true });
      }
      if (sortOrder === "version") {
        return compareVersions(
          right.minecraftVersion,
          left.minecraftVersion,
        );
      }
      return right.updatedAt - left.updatedAt;
    });
  }, [instances, loaderFilter, query, sortOrder, versionFilter]);

  const filtersActive =
    query.trim().length > 0 ||
    loaderFilter !== "all" ||
    versionFilter !== "all" ||
    sortOrder !== "updated";

  function clearFilters() {
    setQuery("");
    setLoaderFilter("all");
    setVersionFilter("all");
    setSortOrder("updated");
  }

  return (
    <section className="page-scroll h-full overflow-y-auto px-7 pt-7 pb-10 xl:px-8 xl:pt-8">
      <div className="mx-auto max-w-[1320px]">
        <InnerHeader
          title="实例"
          description="管理本地游戏目录、Minecraft 版本、内存、Java 与 Mod 加载器。"
          action={
            <button
              type="button"
              onClick={onCreate}
              className="button button-primary button-large"
            >
              <Plus size={17} />
              新建实例
            </button>
          }
        />

        {instances.length > 0 && (
          <div className="view-enter mt-6 flex flex-wrap items-center gap-2 border-y border-border py-4">
            <label className="relative min-w-[220px] flex-1">
              <span className="sr-only">搜索实例</span>
              <Search
                size={16}
                className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-tertiary"
              />
              <input
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                placeholder="搜索名称、版本或 Java"
                className="input"
                style={{ paddingLeft: "34px" }}
              />
              {query && (
                <button
                  type="button"
                  aria-label="清除搜索内容"
                  onClick={() => setQuery("")}
                  className="icon-button absolute top-1/2 right-0.5 h-8 w-8 -translate-y-1/2"
                >
                  <X size={14} />
                </button>
              )}
            </label>

            <label className="sr-only" htmlFor="instance-loader-filter">
              Mod 加载器
            </label>
            <select
              id="instance-loader-filter"
              value={loaderFilter}
              onChange={(event) =>
                setLoaderFilter(event.target.value as LoaderFilter)
              }
              className="select"
              style={{ width: 148 }}
            >
              <option value="all">全部加载器</option>
              <option value="vanilla">Vanilla</option>
              <option value="fabric">Fabric</option>
              <option value="quilt">Quilt</option>
              <option value="forge">Forge</option>
            </select>

            <label className="sr-only" htmlFor="instance-version-filter">
              Minecraft 版本
            </label>
            <select
              id="instance-version-filter"
              value={versionFilter}
              onChange={(event) => setVersionFilter(event.target.value)}
              className="select"
              style={{ width: 156 }}
            >
              <option value="all">全部版本</option>
              {versions.map((version) => (
                <option key={version} value={version}>
                  Minecraft {version}
                </option>
              ))}
            </select>

            <label className="sr-only" htmlFor="instance-sort-order">
              排序方式
            </label>
            <select
              id="instance-sort-order"
              value={sortOrder}
              onChange={(event) =>
                setSortOrder(event.target.value as SortOrder)
              }
              className="select"
              style={{ width: 148 }}
            >
              <option value="updated">最近更新</option>
              <option value="name">按名称排序</option>
              <option value="version">按版本排序</option>
            </select>
          </div>
        )}

        {instances.length === 0 ? (
          <div className="empty-state view-card-enter mt-6 border-t border-border">
            <span className="empty-state-icon">
              <Boxes size={23} strokeWidth={1.7} />
            </span>
            <h2 className="mt-4 text-[20px] font-semibold text-primary">
              还没有实例
            </h2>
            <p className="subtitle mt-2 max-w-[420px]">
              创建实例后，可以在这里管理 Minecraft 版本、Mod 加载器、Java 与启动配置。
            </p>
            <button
              type="button"
              onClick={onCreate}
              className="button button-primary button-large mt-5"
            >
              <Plus size={17} />
              创建实例
            </button>
          </div>
        ) : visibleInstances.length === 0 ? (
          <div className="empty-state view-card-enter mt-4">
            <span className="empty-state-icon">
              <Search size={22} strokeWidth={1.7} />
            </span>
            <h2 className="mt-4 text-[18px] font-semibold text-primary">
              没有匹配的实例
            </h2>
            <p className="subtitle mt-2">调整搜索内容或筛选条件。</p>
            <button
              type="button"
              onClick={clearFilters}
              className="button mt-4"
            >
              清除筛选
            </button>
          </div>
        ) : (
          <>
            <div className="mt-4 flex items-center justify-between gap-4">
              <p className="meta">
                {visibleInstances.length === instances.length
                  ? `${instances.length} 个实例`
                  : `${visibleInstances.length} / ${instances.length} 个实例`}
              </p>
              {filtersActive && (
                <button
                  type="button"
                  onClick={clearFilters}
                  className="button button-ghost min-h-8 px-2 text-xs"
                >
                  <X size={13} />
                  清除筛选
                </button>
              )}
            </div>

            <div className="mt-3 grid grid-cols-[repeat(auto-fill,minmax(290px,1fr))] gap-3">
              {visibleInstances.map((instance) => {
                const selected = instance.id === selectedId;
                const launching = instance.id === pendingLaunchInstanceId;
                const running = instance.id === runningInstanceId;
                const updatedAt = formatUpdatedAt(instance.updatedAt);
                return (
                  <article
                    key={instance.id}
                    tabIndex={0}
                    aria-label={`实例 ${instance.name}`}
                    onClick={() => onSelect(instance.id)}
                    onKeyDown={(event) => {
                      if (event.target !== event.currentTarget) return;
                      if (event.key === "Enter" || event.key === " ") {
                        event.preventDefault();
                        onSelect(instance.id);
                      }
                    }}
                    className={`card view-card-enter overflow-hidden outline-none ${
                      selected
                        ? "border-[var(--text-primary)]"
                        : "hover:border-[var(--border-strong)]"
                    }`}
                  >
                    <div className="flex h-[112px] flex-col justify-between border-b border-border bg-sunken p-4">
                      <div className="flex items-start justify-between gap-3">
                        <span className="badge">{formatModLoader(instance.modLoader)}</span>
                        <div className="flex flex-wrap justify-end gap-1.5">
                          {running && (
                            <span className="badge badge-success">
                              <span className="status-dot status-dot-success" />
                              运行中
                            </span>
                          )}
                          {launching && (
                            <span className="badge badge-warning">
                              <LoaderCircle size={12} className="animate-spin" />
                              启动中
                            </span>
                          )}
                          {selected && !running && !launching && (
                            <span className="badge">当前实例</span>
                          )}
                        </div>
                      </div>
                      <div>
                        <p className="text-[24px] leading-none font-semibold tracking-[-0.025em] text-primary">
                          {instance.minecraftVersion}
                        </p>
                        <p className="meta mt-2">
                          {instance.modLoader === "vanilla"
                            ? "Minecraft Vanilla"
                            : formatModLoaderVersion(
                                instance.modLoader,
                                instance.modLoaderVersion,
                              )}
                        </p>
                      </div>
                    </div>

                    <div className="p-4">
                      <div className="flex items-start justify-between gap-3">
                        <div className="min-w-0">
                          <h2
                            className="truncate text-[18px] font-semibold text-primary"
                            title={instance.name}
                          >
                            {instance.name}
                          </h2>
                          <p className="meta mt-1 truncate">
                            上次更新：
                            {updatedAt === "刚刚更新" ? "刚刚" : updatedAt}
                          </p>
                        </div>
                        <div className="flex shrink-0 gap-0.5">
                          <button
                            type="button"
                            aria-label={`编辑实例 ${instance.name}`}
                            title="编辑实例"
                            onClick={(event) => {
                              event.stopPropagation();
                              onEdit(instance);
                            }}
                            className="icon-button"
                          >
                            <Pencil size={15} />
                          </button>
                          <button
                            type="button"
                            aria-label={`删除实例 ${instance.name}`}
                            title="删除实例"
                            onClick={(event) => {
                              event.stopPropagation();
                              onDelete(instance);
                            }}
                            className="icon-button hover:border-[var(--danger)] hover:text-danger"
                          >
                            <Trash2 size={15} />
                          </button>
                        </div>
                      </div>

                      <dl className="mt-4 grid grid-cols-2 gap-x-4 gap-y-3 border-t border-border pt-3">
                        <div>
                          <dt className="meta">内存</dt>
                          <dd className="mt-0.5 text-[13px] font-medium text-primary">
                            {formatMemory(instance.memoryMb)}
                          </dd>
                        </div>
                        <div className="min-w-0">
                          <dt className="meta">Java</dt>
                          <dd
                            className="mt-0.5 truncate text-[13px] font-medium text-primary"
                            title={instance.javaPath || "自动检测"}
                          >
                            {formatJava(instance.javaPath)}
                          </dd>
                        </div>
                      </dl>

                      <button
                        type="button"
                        aria-label={
                          launching
                            ? `正在启动实例 ${instance.name}`
                            : running
                              ? `查看实例 ${instance.name} 的运行状态`
                              : `启动实例 ${instance.name}`
                        }
                        aria-busy={launching}
                        onClick={(event) => {
                          event.stopPropagation();
                          onLaunch(instance);
                        }}
                        className="button button-primary mt-4 w-full"
                      >
                        {launching ? (
                          <LoaderCircle size={15} className="animate-spin" />
                        ) : (
                          <Play size={15} fill="currentColor" />
                        )}
                        {launching
                          ? "正在启动"
                          : running
                            ? "查看运行状态"
                            : "启动"}
                      </button>
                    </div>
                  </article>
                );
              })}
            </div>
          </>
        )}
      </div>
    </section>
  );
}
