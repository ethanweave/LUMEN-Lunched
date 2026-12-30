export type ViewId =
  | "instances"
  | "mods"
  | "modpacks"
  | "downloads"
  | "settings";

export type ModLoader = "vanilla" | "fabric" | "quilt" | "forge";

export interface ManagedInstance {
  id: string;
  name: string;
  minecraftVersion: string;
  memoryMb: number;
  javaPath: string;
  modLoader: ModLoader;
  modLoaderVersion: string;
  gameDirectory: string;
  instanceDirectory: string;
  configPath: string;
  createdAt: number;
  updatedAt: number;
}

export interface InstanceInput {
  name: string;
  minecraftVersion: string;
  memoryMb: number;
  javaPath: string;
  modLoader: ModLoader;
  modLoaderVersion: string;
}

export interface MemoryPreviewInput {
  memoryMb: number;
  minecraftVersion: string;
  modLoader: ModLoader;
  modLoaderVersion: string;
  javaPath: string;
}

export type MemorySource =
  | "automatic"
  | "instanceOverride"
  | "nativeJvmArgs";

export type MemoryWorkload =
  | "vanilla"
  | "light"
  | "medium"
  | "heavy"
  | "veryHeavy";

export interface MemoryResolution {
  heapMib: number;
  source: MemorySource;
  gcArgs: string[];
  warnings: string[];
  errors: string[];
  snapshot: {
    totalMb: number;
    availableMb: number;
  };
  modCount: number;
  workload: MemoryWorkload;
}

export type JavaRuntimeSource = "managed" | "system" | "local" | "custom";

export interface ManagedJava {
  executable: string;
  version: string;
  majorVersion: number;
  architecture: string;
  vendor: string;
  managed: boolean;
  source: JavaRuntimeSource;
  provider: string;
  component: string;
  available: boolean;
  error: string | null;
}

export interface JavaInstallJob {
  jobId: string;
  majorVersion: number;
  component: string | null;
  stage: string;
  message: string;
  downloadedBytes: number;
  totalBytes: number;
  percent: number;
  error: string | null;
  updatedAt: number;
}

export interface LauncherState {
  instances: ManagedInstance[];
  selectedInstanceId: string | null;
}

export type Instance = ManagedInstance;

export interface ToastMessage {
  id: number;
  message: string;
  detail?: string;
  tone?: "info" | "success" | "error";
}

export interface VanillaVersionSummary {
  id: string;
  type: string;
  releaseTime: string;
  time: string;
  sha1: string;
  complianceLevel: number;
}

export interface VanillaManifest {
  latestRelease: string;
  latestSnapshot: string;
  versions: VanillaVersionSummary[];
  fetchedAt: number;
  fromCache: boolean;
}

export type InstallStage =
  | "preparing"
  | "downloading"
  | "extracting"
  | "completed"
  | "cancelled"
  | "failed";

export interface InstallJobSnapshot {
  jobId: string;
  instanceId: string;
  instanceName: string;
  versionId: string;
  stage: InstallStage;
  message: string;
  percent: number;
  totalBytes: number;
  completedBytes: number;
  totalFiles: number;
  completedFiles: number;
  downloadedFiles: number;
  reusedFiles: number;
  librariesTotal: number;
  librariesCompleted: number;
  assetsTotal: number;
  assetsCompleted: number;
  clientTotal: number;
  clientCompleted: number;
  error: string | null;
  updatedAt: number;
}

export interface InstalledVanillaVersion {
  versionId: string;
  versionType: string;
  installedAt: number;
  verifiedAt: number;
  clientJar: string;
  versionJson: string;
  nativesDirectory: string;
  assetIndexId: string;
  assetIndexPath: string;
  libraryFiles: number;
  assetFiles: number;
  nativeFiles: number;
  totalBytes: number;
  downloadedFiles: number;
  reusedFiles: number;
}

export interface VanillaInstanceState {
  instanceId: string;
  installedVersions: InstalledVanillaVersion[];
  activeJob: InstallJobSnapshot | null;
}

export interface InstallResult {
  instanceId: string;
  versionId: string;
  alreadyUpToDate: boolean;
  downloadedFiles: number;
  reusedFiles: number;
  installed: InstalledVanillaVersion;
}

export type AccountSessionStatus =
  | "signed_out"
  | "restoring"
  | "authenticated"
  | "needs_reauth"
  | "error";

export interface AccountMetadata {
  id: string;
  uuid: string;
  name: string;
  skinUrl: string | null;
  capeUrl: string | null;
  addedAt: number;
  lastAuthenticatedAt: number;
  lastProfileAt: number;
}

export interface OAuthConfigState {
  clientId: string;
  configured: boolean;
  source: "environment" | "build" | "file" | "missing";
}

export interface AccountState {
  accounts: AccountMetadata[];
  activeAccountId: string | null;
  sessionStatus: AccountSessionStatus;
  lastError: string | null;
  oauthConfig: OAuthConfigState;
}

export interface DeviceLoginSession {
  flowId: string;
  userCode: string;
  verificationUri: string;
  expiresInSeconds: number;
  intervalSeconds: number;
  message: string;
}

export interface BrowserLoginSession {
  flowId: string;
  authorizationUrl: string;
  expiresInSeconds: number;
  message: string;
  browserOpened: boolean;
  browserOpenError: string | null;
}

export type MicrosoftAuthStage =
  | "requesting_code"
  | "waiting_for_user"
  | "exchanging_token"
  | "microsoft_token"
  | "xbox_live"
  | "xsts"
  | "minecraft_auth"
  | "profile"
  | "saving"
  | "completed"
  | "failed"
  | "cancelled";

export interface MicrosoftAuthProgress {
  flowId: string;
  stage: MicrosoftAuthStage;
  message: string;
  error: string | null;
}

export type GameStatus =
  | "validating"
  | "preparing_java"
  | "preparing"
  | "starting"
  | "running"
  | "stopping"
  | "normal_exit"
  | "abnormal_exit"
  | "stopped"
  | "failed";

export interface GameDiagnosis {
  code: string;
  title: string;
  summary: string;
  archivePath: string | null;
  crashReportPath: string | null;
}

export type GameArtifactKind = "log" | "diagnostic" | "crash_report";

export interface GameLaunchSnapshot {
  jobId: string;
  instanceId: string;
  instanceName: string;
  versionId: string;
  status: GameStatus;
  message: string;
  progress: number;
  pid: number | null;
  startedAt: number | null;
  endedAt: number | null;
  durationMs: number | null;
  exitCode: number | null;
  error: string | null;
  updatedAt: number;
  sessionLogPath?: string | null;
  diagnosis?: GameDiagnosis | null;
}

export interface GameLogEntry {
  jobId: string;
  sequence: number;
  timestamp: number;
  stream: "stdout" | "stderr" | "launcher" | string;
  line: string;
}

export interface FabricLoaderSummary {
  version: string;
  stable: boolean;
  minecraftVersion: string;
}

export interface FabricInstallResult {
  instanceId: string;
  minecraftVersion: string;
  loaderVersion: string;
  profileId: string;
  mainClass: string;
  libraries: number;
  launchJsonPath: string;
  installedAt: number;
  verifiedAt: number;
}

export interface FabricInstallSnapshot {
  instanceId: string;
  minecraftVersion: string;
  loaderVersion: string;
  stage: string;
  message: string;
  progress: number;
  error: string | null;
  updatedAt: number;
}

export interface ModLoaderState {
  loader: ModLoader;
  requestedVersion: string;
  installedVersion: string | null;
  installed: boolean;
  launchJsonPath: string | null;
}

export interface ModSearchHit {
  projectId: string;
  slug: string;
  title: string;
  description: string;
  author: string;
  iconUrl: string | null;
  downloads: number;
  follows: number;
  categories: string[];
  displayCategories: string[];
  versions: string[];
  clientSide: string;
  serverSide: string;
  dateModified: string;
}

export interface ModSearchResult {
  hits: ModSearchHit[];
  offset: number;
  limit: number;
  totalHits: number;
}

export interface ModProject {
  id: string;
  slug: string;
  title: string;
  description: string;
  body: string;
  projectType: string;
  author: string;
  iconUrl: string | null;
  downloads: number;
  follows: number;
  categories: string[];
  displayCategories: string[];
  gameVersions: string[];
  loaders: string[];
  versions: string[];
  clientSide: string;
  serverSide: string;
  sourceUrl: string | null;
  issuesUrl: string | null;
  wikiUrl: string | null;
  dateModified: string;
}

export interface ModDependency {
  versionId: string | null;
  projectId: string | null;
  dependencyType: string;
}

export interface ModFile {
  url: string;
  filename: string;
  primary: boolean;
  size: number;
  sha1: string;
  sha512: string;
}

export interface ModVersion {
  id: string;
  projectId: string;
  name: string;
  versionNumber: string;
  versionType: string;
  gameVersions: string[];
  loaders: string[];
  dependencies: ModDependency[];
  files: ModFile[];
  datePublished: string;
  downloads: number;
  environment: string | null;
}

export interface InstalledModDependency {
  projectId: string | null;
  versionId: string | null;
  dependencyType: string;
}

export interface InstalledMod {
  projectId: string;
  versionId: string;
  slug: string;
  title: string;
  versionNumber: string;
  filename: string;
  enabled: boolean;
  sha1: string;
  sha512: string;
  size: number;
  iconUrl: string | null;
  installedAt: number;
  dependencies: InstalledModDependency[];
}

export interface ModPlanItem {
  projectId: string;
  versionId: string;
  title: string;
  versionNumber: string;
  filename: string;
  iconUrl: string | null;
  alreadyInstalled: boolean;
  isDependency: boolean;
}

export interface ModInstallPlan {
  instanceId: string;
  minecraftVersion: string;
  loader: ModLoader;
  loaderVersion: string;
  targetProjectId: string;
  targetVersionId: string;
  items: ModPlanItem[];
}

export interface ModInstallResult {
  targetProjectId: string;
  installed: InstalledMod[];
}

export interface ModInstallSnapshot {
  jobId: string;
  instanceId: string;
  stage: string;
  message: string;
  current: number;
  total: number;
  percent: number;
  modTitle: string | null;
  error: string | null;
  updatedAt: number;
}

export interface ModpackSearchHit {
  projectId: string;
  slug: string;
  title: string;
  description: string;
  author: string;
  iconUrl: string | null;
  downloads: number;
  follows: number;
  categories: string[];
  displayCategories: string[];
  gameVersions: string[];
  loaders: string[];
  dateModified: string;
}

export interface ModpackSearchResult {
  hits: ModpackSearchHit[];
  offset: number;
  limit: number;
  totalHits: number;
}

export interface ModpackProject {
  id: string;
  slug: string;
  title: string;
  description: string;
  body: string;
  author: string;
  iconUrl: string | null;
  downloads: number;
  follows: number;
  categories: string[];
  displayCategories: string[];
  gameVersions: string[];
  loaders: string[];
  versions: string[];
  sourceUrl: string | null;
  issuesUrl: string | null;
  wikiUrl: string | null;
  dateModified: string;
}

export interface ModpackVersionFile {
  url: string;
  filename: string;
  primary: boolean;
  size: number;
  sha1: string;
  sha512: string;
}

export interface ModpackVersion {
  id: string;
  projectId: string;
  name: string;
  versionNumber: string;
  versionType: string;
  gameVersions: string[];
  loaders: string[];
  files: ModpackVersionFile[];
  datePublished: string;
  downloads: number;
}

export interface ModpackArchiveInspection {
  fileName: string;
  packName: string;
  versionNumber: string;
  minecraftVersion: string;
  loader: string;
  loaderVersion: string;
  files: number;
  totalBytes: number;
  overrides: number;
  warnings: string[];
}

export interface InstalledModpack {
  instanceId: string;
  instanceName: string;
  projectId: string | null;
  versionId: string | null;
  slug: string | null;
  title: string;
  versionNumber: string;
  minecraftVersion: string;
  loader: string;
  loaderVersion: string;
  iconUrl: string | null;
  source: string;
  installedAt: number;
  updatedAt: number;
  fileCount: number;
  totalBytes: number;
}

export interface ModpackInstallResult {
  instanceId: string;
  instanceName: string;
  pack: InstalledModpack;
  filesDownloaded: number;
  filesReused: number;
  overridesApplied: number;
  warnings: string[];
}

export interface ModpackUpdateInfo {
  instanceId: string;
  instanceName: string;
  projectId: string | null;
  currentVersionId: string | null;
  currentVersionNumber: string | null;
  latestVersionId: string | null;
  latestVersionNumber: string | null;
  latestVersionType: string | null;
  updateAvailable: boolean;
  gameVersions: string[];
  loaders: string[];
  datePublished: string | null;
  error: string | null;
}

export interface ModpackUpdateResult {
  pack: InstalledModpack;
  backupPath: string | null;
  addedFiles: number;
  updatedFiles: number;
  removedFiles: number;
  preservedFiles: number;
  warnings: string[];
}

export interface ModpackExportResult {
  path: string;
  fileName: string;
  files: number;
  totalBytes: number;
  manifestFiles: number;
  overrideFiles: number;
  warnings: string[];
}

export interface ModpackInstallSnapshot {
  jobId: string;
  operation: string;
  instanceId: string | null;
  packTitle: string;
  stage: string;
  message: string;
  current: number;
  total: number;
  percent: number;
  error: string | null;
  updatedAt: number;
}
