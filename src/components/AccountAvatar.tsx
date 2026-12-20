import { useEffect, useState, type CSSProperties } from "react";
import type { AccountMetadata } from "../types";

interface AccountAvatarProps {
  account: Pick<AccountMetadata, "name" | "uuid" | "skinUrl"> | null;
  className?: string;
}

interface TextureSize {
  width: number;
  height: number;
}

export function AccountAvatar({ account, className = "size-9" }: AccountAvatarProps) {
  const [textureSize, setTextureSize] = useState<TextureSize | null>(null);
  const [failed, setFailed] = useState(false);
  const skinUrl = account?.skinUrl ?? null;

  useEffect(() => {
    setTextureSize(null);
    setFailed(false);
  }, [skinUrl]);

  const initial = Array.from(account?.name ?? "?")[0]?.toUpperCase() ?? "?";
  const skinStyle: CSSProperties | undefined =
    skinUrl && textureSize && !failed
      ? {
          backgroundImage: `url("${skinUrl}")`,
          backgroundSize: `${(textureSize.width / 8) * 100}% ${
            (textureSize.height / 8) * 100
          }%`,
          backgroundPosition: `${
            textureSize.width > 8 ? (8 / (textureSize.width - 8)) * 100 : 0
          }% ${textureSize.height > 8 ? (8 / (textureSize.height - 8)) * 100 : 0}%`,
          imageRendering: "pixelated",
        }
      : undefined;

  return (
    <span
      className={`relative grid shrink-0 place-items-center overflow-hidden rounded-[13px] bg-gradient-to-br from-[#d9ff8c] via-[#90e893] to-[#3aa988] text-[12px] font-extrabold text-[#0a1b14] shadow-[inset_0_0_0_1px_rgba(255,255,255,.25)] ${className}`}
      aria-label={account ? `${account.name} 的头像` : "未登录账号"}
    >
      {skinStyle ? (
        <span
          className="absolute inset-0 bg-no-repeat"
          style={skinStyle}
          role="img"
          aria-label={`${account?.name ?? ""} 的 Minecraft 皮肤头像`}
        />
      ) : (
        <span aria-hidden="true">{initial}</span>
      )}
      {skinUrl && !skinStyle && !failed && (
        <img
          src={skinUrl}
          alt=""
          className="hidden"
          referrerPolicy="no-referrer"
          onLoad={(event) => {
            const image = event.currentTarget;
            if (image.naturalWidth >= 32 && image.naturalHeight >= 16) {
              setTextureSize({
                width: image.naturalWidth,
                height: image.naturalHeight,
              });
            } else {
              setFailed(true);
            }
          }}
          onError={() => setFailed(true)}
        />
      )}
    </span>
  );
}
