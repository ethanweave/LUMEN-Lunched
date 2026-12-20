import * as THREE from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { EffectComposer } from "three/addons/postprocessing/EffectComposer.js";
import { RenderPass } from "three/addons/postprocessing/RenderPass.js";
import { UnrealBloomPass } from "three/addons/postprocessing/UnrealBloomPass.js";
import { ShaderPass } from "three/addons/postprocessing/ShaderPass.js";
import { OutputPass } from "three/addons/postprocessing/OutputPass.js";

const WIDTH = 2560;
const HEIGHT = 1440;
const TAU = Math.PI * 2;
const clamp = (value, low = 0, high = 1) => Math.min(high, Math.max(low, value));
const lerp = (a, b, t) => a + (b - a) * t;
const smoothstep = (edge0, edge1, value) => {
  const t = clamp((value - edge0) / (edge1 - edge0));
  return t * t * (3 - 2 * t);
};
const fract = (value) => value - Math.floor(value);

function mulberry32(seed) {
  let state = seed >>> 0;
  return () => {
    state += 0x6d2b79f5;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const random = mulberry32(8013);
const hash2 = (x, z) => fract(Math.sin(x * 127.1 + z * 311.7) * 43758.5453123);

function valueNoise(x, z) {
  const ix = Math.floor(x);
  const iz = Math.floor(z);
  const fx = x - ix;
  const fz = z - iz;
  const ux = fx * fx * (3 - 2 * fx);
  const uz = fz * fz * (3 - 2 * fz);
  const a = hash2(ix, iz);
  const b = hash2(ix + 1, iz);
  const c = hash2(ix, iz + 1);
  const d = hash2(ix + 1, iz + 1);
  return lerp(lerp(a, b, ux), lerp(c, d, ux), uz);
}

function fbm(x, z, octaves = 4) {
  let total = 0;
  let amplitude = 0.5;
  let frequency = 1;
  let norm = 0;
  for (let i = 0; i < octaves; i += 1) {
    total += valueNoise(x * frequency, z * frequency) * amplitude;
    norm += amplitude;
    amplitude *= 0.5;
    frequency *= 2.03;
  }
  return total / norm;
}

const renderer = new THREE.WebGLRenderer({
  antialias: true,
  powerPreference: "high-performance",
  preserveDrawingBuffer: true,
});
renderer.setSize(WIDTH, HEIGHT);
renderer.setPixelRatio(1);
renderer.shadowMap.enabled = true;
renderer.shadowMap.type = THREE.PCFSoftShadowMap;
renderer.outputColorSpace = THREE.SRGBColorSpace;
renderer.toneMapping = THREE.ACESFilmicToneMapping;
renderer.toneMappingExposure = 1.13;
document.body.appendChild(renderer.domElement);

const scene = new THREE.Scene();
scene.fog = new THREE.FogExp2(0x4f8587, 0.00315);

const camera = new THREE.PerspectiveCamera(43, WIDTH / HEIGHT, 0.1, 420);
const HERO_CAMERA = {
  position: new THREE.Vector3(-18, 39.5, 78),
  target: new THREE.Vector3(8, 22, -11),
  fov: 46,
};
const CARD_CAMERA = {
  position: new THREE.Vector3(0, 40, 61),
  target: new THREE.Vector3(23, 27, -6),
  fov: 43,
};

camera.position.copy(HERO_CAMERA.position);
camera.fov = HERO_CAMERA.fov;
camera.lookAt(HERO_CAMERA.target);
camera.updateProjectionMatrix();
camera.updateMatrixWorld();

// Derive a world-space sun direction that lands in the upper-right of the hero frame.
const sunDirection = new THREE.Vector3(0.58, 0.48, 0.5)
  .unproject(camera)
  .sub(camera.position)
  .normalize();

// Sky ------------------------------------------------------------------------
const skyMaterial = new THREE.ShaderMaterial({
  side: THREE.BackSide,
  depthWrite: false,
  fog: false,
  uniforms: {
    uTime: { value: 0 },
    uSunDir: { value: sunDirection },
    uTheme: { value: 0 },
    uZenith: { value: new THREE.Color("#082b43") },
    uMidSky: { value: new THREE.Color("#2d7a8c") },
    uHorizon: { value: new THREE.Color("#e9a86d") },
    uLowSky: { value: new THREE.Color("#214c59") },
    uSunColor: { value: new THREE.Color("#ffd39a") },
  },
  vertexShader: `
    varying vec3 vDirection;
    void main() {
      vDirection = normalize(position);
      gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
    }
  `,
  fragmentShader: `
    precision highp float;
    varying vec3 vDirection;
    uniform float uTime;
    uniform float uTheme;
    uniform vec3 uSunDir;
    uniform vec3 uZenith;
    uniform vec3 uMidSky;
    uniform vec3 uHorizon;
    uniform vec3 uLowSky;
    uniform vec3 uSunColor;

    float hash(vec2 p) {
      return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453123);
    }
    float noise(vec2 p) {
      vec2 i = floor(p);
      vec2 f = fract(p);
      f = f * f * (3.0 - 2.0 * f);
      return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x),
                 mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
    }
    float fbm(vec2 p) {
      float v = 0.0;
      float a = 0.5;
      for (int i = 0; i < 4; i++) {
        v += a * noise(p);
        p = p * 2.02 + vec2(11.7, 5.3);
        a *= 0.5;
      }
      return v;
    }

    void main() {
      vec3 dir = normalize(vDirection);
      float height = dir.y;
      vec3 color = mix(uLowSky, uHorizon, smoothstep(-0.22, 0.035, height));
      color = mix(color, uMidSky, smoothstep(0.02, 0.30, height));
      color = mix(color, uZenith, smoothstep(0.22, 0.88, height));

      float sunAmount = max(dot(dir, normalize(uSunDir)), 0.0);
      vec3 sunGlow = uSunColor * (pow(sunAmount, 8.0) * 0.23 + pow(sunAmount, 48.0) * 0.55);
      sunGlow += vec3(1.0, 0.84, 0.58) * pow(sunAmount, 900.0) * 7.0;
      color += sunGlow;

      if (uTheme > 0.5 && uTheme < 1.5) {
        float azimuth = atan(dir.x, -dir.z);
        float upper = dir.y;
        float ribbonA = exp(-pow((upper - (0.27 + 0.095 * sin(azimuth * 2.7 + 0.8))) * 7.5, 2.0));
        float ribbonB = exp(-pow((upper - (0.43 + 0.075 * sin(azimuth * 3.8 - 0.5))) * 10.0, 2.0));
        float ribbonC = exp(-pow((upper - (0.35 + 0.12 * sin(azimuth * 4.6 + 1.7))) * 8.5, 2.0));
        float curtain = 0.58 + 0.42 * sin(azimuth * 17.0 + sin(azimuth * 5.0) * 2.2);
        vec3 auroraA = mix(vec3(0.10, 0.98, 0.64), vec3(0.28, 0.42, 1.0), smoothstep(0.05, 0.8, sin(azimuth * 3.1) * 0.5 + 0.5));
        vec3 auroraC = mix(vec3(0.52, 0.30, 1.0), vec3(0.18, 0.82, 0.82), smoothstep(-0.2, 0.5, sin(azimuth * 2.2 + 0.6)));
        color += auroraA * (ribbonA * curtain * 1.08 + ribbonB * (1.0 - curtain * 0.5) * 0.5);
        color += auroraC * ribbonC * (0.54 + 0.46 * sin(azimuth * 13.0 + 0.4)) * 0.72;
        vec2 starCell = floor(dir.xz / max(dir.y, 0.02) * 170.0);
        float star = pow(hash(starCell), 74.0) * smoothstep(0.18, 0.48, upper);
        color += vec3(0.72, 0.88, 1.0) * star * 1.15;
      }

      vec2 cloudUv = dir.xz / (dir.y + 0.20) * 0.72;
      cloudUv += vec2(uTime * 0.006, 0.0);
      float cloudNoise = fbm(cloudUv * 1.4 + vec2(1.9, 7.4));
      float detail = fbm(cloudUv * 3.2 - vec2(4.1, 2.5));
      float cloudBand = smoothstep(0.015, 0.15, height) * (1.0 - smoothstep(0.34, 0.62, height));
      float cloud = smoothstep(0.58, 0.78, cloudNoise * 0.72 + detail * 0.34) * cloudBand;
      vec3 cloudColor = mix(vec3(0.42, 0.64, 0.67), vec3(1.0, 0.82, 0.66), 0.5 + 0.5 * sunAmount);
      color = mix(color, cloudColor, cloud * 0.34);

      float horizonGlow = exp(-max(height, 0.0) * 12.0) * (0.25 + 0.75 * pow(sunAmount, 3.0));
      color += uSunColor * horizonGlow * 0.11;
      gl_FragColor = vec4(color, 1.0);
    }
  `,
});
const sky = new THREE.Mesh(new THREE.SphereGeometry(300, 48, 32), skyMaterial);
sky.renderOrder = -20;
scene.add(sky);

// Lighting -------------------------------------------------------------------
const hemisphere = new THREE.HemisphereLight(0xaedfff, 0x17362e, 0.68);
scene.add(hemisphere);

const sunLight = new THREE.DirectionalLight(0xffc98f, 2.55);
sunLight.position.copy(sunDirection).multiplyScalar(95);
sunLight.castShadow = true;
sunLight.shadow.mapSize.set(4096, 4096);
sunLight.shadow.camera.left = -70;
sunLight.shadow.camera.right = 70;
sunLight.shadow.camera.top = 62;
sunLight.shadow.camera.bottom = -55;
sunLight.shadow.camera.near = 5;
sunLight.shadow.camera.far = 230;
sunLight.shadow.bias = -0.00045;
sunLight.shadow.normalBias = 0.055;
scene.add(sunLight);
scene.add(sunLight.target);
sunLight.target.position.set(7, 8, -6);

const coolFill = new THREE.DirectionalLight(0x7fd5e2, 0.58);
coolFill.position.set(-45, 26, 46);
coolFill.target.position.set(10, 11, -8);
scene.add(coolFill, coolFill.target);

const warmBounce = new THREE.PointLight(0xff9c50, 32, 42, 2.0);
warmBounce.position.set(24, 23, 2);
scene.add(warmBounce);

// Shared textures -------------------------------------------------------------
function createGrainTexture() {
  const size = 128;
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const context = canvas.getContext("2d");
  const image = context.createImageData(size, size);
  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      const index = (y * size + x) * 4;
      const coarse = hash2(Math.floor(x / 8), Math.floor(y / 8)) * 16;
      const fine = hash2(x, y) * 22;
      const strata = Math.sin(y * 0.56 + hash2(Math.floor(x / 12), Math.floor(y / 12)) * 4) * 7;
      const shade = clamp(218 + coarse + fine + strata, 188, 255);
      image.data[index] = shade;
      image.data[index + 1] = shade;
      image.data[index + 2] = shade;
      image.data[index + 3] = 255;
    }
  }
  context.putImageData(image, 0, 0);
  const texture = new THREE.CanvasTexture(canvas);
  texture.wrapS = THREE.RepeatWrapping;
  texture.wrapT = THREE.RepeatWrapping;
  texture.colorSpace = THREE.SRGBColorSpace;
  texture.anisotropy = 8;
  return texture;
}

function createSoftTexture(mode = "mist") {
  const size = 256;
  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const context = canvas.getContext("2d");
  if (mode === "cloud") {
    const puffs = [
      [78, 158, 82, 34],
      [130, 138, 96, 42],
      [191, 159, 72, 31],
      [229, 173, 54, 25],
      [108, 174, 84, 28],
      [164, 172, 91, 29],
    ];
    for (const [x, y, rx, ry] of puffs) {
      const gradient = context.createRadialGradient(x, y, 0, x, y, rx);
      gradient.addColorStop(0, "rgba(255,255,255,0.64)");
      gradient.addColorStop(0.45, "rgba(255,255,255,0.36)");
      gradient.addColorStop(1, "rgba(255,255,255,0)");
      context.save();
      context.translate(x, y);
      context.scale(1, ry / rx);
      context.translate(-x, -y);
      context.fillStyle = gradient;
      context.fillRect(0, 0, size, size);
      context.restore();
    }
  } else {
    for (let i = 0; i < 8; i += 1) {
      const x = 128 + (random() - 0.5) * 100;
      const y = 128 + (random() - 0.5) * 80;
      const radius = 62 + random() * 48;
      const gradient = context.createRadialGradient(x, y, 0, x, y, radius);
      gradient.addColorStop(0, "rgba(255,255,255,0.26)");
      gradient.addColorStop(0.45, "rgba(255,255,255,0.15)");
      gradient.addColorStop(1, "rgba(255,255,255,0)");
      context.fillStyle = gradient;
      context.fillRect(0, 0, size, size);
    }
  }
  const texture = new THREE.CanvasTexture(canvas);
  texture.colorSpace = THREE.SRGBColorSpace;
  return texture;
}

const grainTexture = createGrainTexture();
const mistTexture = createSoftTexture("mist");
const cloudTexture = createSoftTexture("cloud");

// Terrain --------------------------------------------------------------------
const TERRAIN_MIN_X = -92.8;
const TERRAIN_MAX_X = 96;
const TERRAIN_MIN_Z = -102.4;
const TERRAIN_MAX_Z = 48;
const TERRAIN_CELL = 3.2;
const TERRAIN_LEVEL = 3;

function riverCenter(z) {
  return 10 * Math.sin((z + 45) * 0.04) + 3 * Math.sin(z * 0.115) + 5;
}

function riverHalfWidth(z) {
  return 5.2 + Math.sin(z * 0.075 + 0.6) * 1.05;
}

function rawTerrainHeight(x, z) {
  const rx = riverCenter(z);
  const halfWidth = riverHalfWidth(z);
  const distance = Math.abs(x - rx);
  const bank = smoothstep(halfWidth * 0.72, halfWidth + 18.0, distance);
  const broad = fbm(x * 0.043 + 12.3, z * 0.043 - 8.1, 4);
  const detail = fbm(x * 0.115 - 2.8, z * 0.115 + 4.2, 3);

  let height = -1.9 + bank * (7.8 + broad * 9.5 + detail * 2.4);

  if (x > rx) {
    const cliff = smoothstep(rx + 16.5, rx + 27.5, x);
    height += cliff * (7.6 + broad * 8.2 + detail * 2.0);
  } else {
    const westernRidge = smoothstep(rx - 16.0, rx - 37.0, x);
    height += westernRidge * (4.0 + broad * 7.5 + detail * 1.8);
  }

  if (z < -39) {
    const farRise = smoothstep(-39, -100, z);
    const ridge = fbm(x * 0.028 + 4.5, z * 0.032 + 1.2, 4);
    const gap = smoothstep(4, 26, distance);
    const skyWindow = smoothstep(12, 23, x) * (1 - smoothstep(41, 56, x));
    height += farRise * (9 + ridge * 28 + gap * 11) * (1 - skyWindow * 0.68);
  }

  if (z > 12 && x < rx - 12) {
    const foregroundRidge = smoothstep(12, 42, z) * smoothstep(rx - 12, rx - 33, x);
    height += foregroundRidge * (4.0 + broad * 7.0);
  }

  // A deliberate box-canyon on the eastern plateau feeds the main cliff cascade.
  if (z >= 9 && z <= 15 && x >= 19 && x <= 34) {
    return -2;
  }
  if (z >= 9 && z <= 15 && x > 34 && x <= 51) {
    return 15;
  }

  return Math.round(height);
}

const heightCache = new Map();
function terrainHeight(x, z) {
  const cellX = Math.floor(x / TERRAIN_CELL);
  const cellZ = Math.floor(z / TERRAIN_CELL);
  const key = `${cellX},${cellZ}`;
  if (!heightCache.has(key)) {
    const sampleX = (cellX + 0.5) * TERRAIN_CELL;
    const sampleZ = (cellZ + 0.5) * TERRAIN_CELL;
    heightCache.set(key, Math.floor((rawTerrainHeight(sampleX, sampleZ) + 0.8) / TERRAIN_LEVEL) * TERRAIN_LEVEL);
  }
  return heightCache.get(key);
}

function surfaceType(x, z, height) {
  const rx = riverCenter(z);
  const distance = Math.abs(x - rx);
  const halfWidth = riverHalfWidth(z);
  if (height <= 3 && distance < halfWidth + 4.2) return "sand";
  if (height >= 24 && z < -46) return "snow";
  if (height >= 18 || (height >= 13 && z < -38)) return "stone";
  return "grass";
}

const palette = {
  grass: ["#246b47", "#2f8050", "#3a9255", "#4da15c", "#1e6044"],
  sunlitGrass: ["#6aae54", "#86bd5a", "#5b9f4c"],
  dirt: ["#584532", "#665039", "#4a3b2e", "#70583e"],
  stone: ["#50636a", "#5e7276", "#6d8180", "#45575e", "#7b8984"],
  sand: ["#b7a56f", "#c8b47a", "#a69161", "#d4bf85"],
  snow: ["#d5e2dc", "#bcd3d0", "#eef4e9", "#a9c8ca"],
};

function chooseColor(list, x, z, salt = 0) {
  const index = Math.floor(hash2(x * 1.37 + salt, z * 1.91 - salt) * list.length);
  return new THREE.Color(list[Math.abs(index) % list.length]);
}

class VoxelMeshBuilder {
  constructor() {
    this.positions = [];
    this.normals = [];
    this.colors = [];
    this.uvs = [];
    this.indices = [];
  }

  quad(corners, normals, colors, uvs) {
    const base = this.positions.length / 3;
    for (let i = 0; i < 4; i += 1) {
      this.positions.push(...corners[i]);
      this.normals.push(...normals);
      this.colors.push(colors[i].r, colors[i].g, colors[i].b);
      this.uvs.push(...uvs[i]);
    }
    this.indices.push(base, base + 1, base + 2, base, base + 2, base + 3);
  }

  build() {
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute("position", new THREE.Float32BufferAttribute(this.positions, 3));
    geometry.setAttribute("normal", new THREE.Float32BufferAttribute(this.normals, 3));
    geometry.setAttribute("color", new THREE.Float32BufferAttribute(this.colors, 3));
    geometry.setAttribute("uv", new THREE.Float32BufferAttribute(this.uvs, 2));
    geometry.setIndex(this.indices);
    geometry.computeBoundingSphere();
    return geometry;
  }
}

const terrainBuilder = new VoxelMeshBuilder();
const baseUV = [[0, 0], [0, 1], [1, 1], [1, 0]];

function tintColor(color, amount) {
  return color.clone().multiplyScalar(amount);
}

function sideFaceGeometry(x0, x1, z0, z1, y0, y1, direction) {
  let corners;
  let normal;
  if (direction === "+x") {
    corners = [[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]];
    normal = [1, 0, 0];
  } else if (direction === "-x") {
    corners = [[x0, y0, z1], [x0, y0, z0], [x0, y1, z0], [x0, y1, z1]];
    normal = [-1, 0, 0];
  } else if (direction === "+z") {
    corners = [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]];
    normal = [0, 0, 1];
  } else {
    corners = [[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]];
    normal = [0, 0, -1];
  }
  return { corners, normal };
}

for (let x = TERRAIN_MIN_X; x < TERRAIN_MAX_X; x += TERRAIN_CELL) {
  for (let z = TERRAIN_MIN_Z; z < TERRAIN_MAX_Z; z += TERRAIN_CELL) {
    const x0 = x;
    const x1 = x + TERRAIN_CELL;
    const z0 = z;
    const z1 = z + TERRAIN_CELL;
    const centerX = (x0 + x1) * 0.5;
    const centerZ = (z0 + z1) * 0.5;
    const height = terrainHeight(centerX, centerZ);
    if (height < -3) continue;
    const type = surfaceType(centerX, centerZ, height);
    const variation = 0.9 + fbm(centerX * 0.16 + 6, centerZ * 0.16 - 2, 2) * 0.24;
    const topColor = chooseColor(palette[type], centerX, centerZ, type.length).multiplyScalar(variation);
    const uvShift = hash2(centerX + 17, centerZ - 4);
    const uvs = baseUV.map(([u, v]) => [
      u * 1.35 + uvShift * 0.1,
      v * 1.35 + hash2(centerZ + 3, centerX + 9) * 0.1,
    ]);
    terrainBuilder.quad(
      [[x0, height, z0], [x0, height, z1], [x1, height, z1], [x1, height, z0]],
      [0, 1, 0],
      [topColor, topColor, topColor, topColor],
      uvs,
    );

    const neighbors = [
      ["+x", centerX + TERRAIN_CELL, centerZ],
      ["-x", centerX - TERRAIN_CELL, centerZ],
      ["+z", centerX, centerZ + TERRAIN_CELL],
      ["-z", centerX, centerZ - TERRAIN_CELL],
    ];

    for (const [direction, nx, nz] of neighbors) {
      const neighborHeight = terrainHeight(nx, nz);
      if (neighborHeight >= height) continue;
      for (let layer = Math.max(neighborHeight, -3); layer < height; layer += TERRAIN_LEVEL) {
        const layerTop = Math.min(layer + TERRAIN_LEVEL, height);
        const depth = Math.floor((height - layerTop) / TERRAIN_LEVEL);
        let materialType = type;
        if (type === "grass") {
          materialType = depth <= 1 ? "dirt" : "stone";
        } else if (type === "snow") {
          materialType = depth < 1 ? "snow" : "stone";
        } else if (type === "sand") {
          materialType = depth < 1 ? "sand" : "stone";
        }
        const faceColor = chooseColor(palette[materialType], centerX + layer, centerZ - layer, layer + 5);
        const sideShade = direction === "+x" ? 0.89 : direction === "-x" ? 0.94 : direction === "+z" ? 0.84 : 0.9;
        faceColor.multiplyScalar((0.965 + hash2(centerX + layer * 5, centerZ - layer * 3) * 0.06) * sideShade);
        const colors = [tintColor(faceColor, 0.88), tintColor(faceColor, 0.95), tintColor(faceColor, 1.06), tintColor(faceColor, 1.0)];
        if (type === "grass" && depth === 0) {
          const grassLip = chooseColor(palette.sunlitGrass, centerX, centerZ, 3).multiplyScalar(sideShade);
          colors[2].lerp(grassLip, 0.78);
          colors[3].lerp(grassLip, 0.68);
        }
        const face = sideFaceGeometry(x0, x1, z0, z1, layer, layerTop, direction);
        const faceUvs = baseUV.map(([u, v]) => [u * 1.25, v * 1.08 + layer * 0.07]);
        terrainBuilder.quad(face.corners, face.normal, colors, faceUvs);
      }
    }
  }
}

const terrainMaterial = new THREE.MeshStandardMaterial({
  map: grainTexture,
  vertexColors: true,
  roughness: 0.91,
  metalness: 0.01,
});
const terrain = new THREE.Mesh(terrainBuilder.build(), terrainMaterial);
terrain.castShadow = true;
terrain.receiveShadow = true;
scene.add(terrain);

// Water ----------------------------------------------------------------------
function createWaterMaterial() {
  return new THREE.ShaderMaterial({
    transparent: false,
    fog: false,
    uniforms: {
      uTime: { value: 0 },
      uSunDir: { value: sunDirection },
      uDeep: { value: new THREE.Color("#042d3c") },
      uMid: { value: new THREE.Color("#0a5b68") },
      uBright: { value: new THREE.Color("#43b2aa") },
      uSky: { value: new THREE.Color("#ca9b72") },
      uSun: { value: new THREE.Color("#ffd49d") },
      uFog: { value: new THREE.Color("#4f8587") },
    },
    vertexShader: `
      varying vec3 vWorld;
      void main() {
        vec4 world = modelMatrix * vec4(position, 1.0);
        vWorld = world.xyz;
        gl_Position = projectionMatrix * viewMatrix * world;
      }
    `,
    fragmentShader: `
      precision highp float;
      varying vec3 vWorld;
      uniform float uTime;
      uniform vec3 uSunDir;
      uniform vec3 uDeep;
      uniform vec3 uMid;
      uniform vec3 uBright;
      uniform vec3 uSky;
      uniform vec3 uSun;
      uniform vec3 uFog;

      float hash(vec2 p) { return fract(sin(dot(p, vec2(41.3, 289.1))) * 45758.5453); }
      float noise(vec2 p) {
        vec2 i = floor(p), f = fract(p);
        f = f * f * (3.0 - 2.0 * f);
        return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x),
                   mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
      }

      void main() {
        vec2 p = vWorld.xz;
        float t = uTime;
        float waveA = sin(p.x * 0.42 + p.y * 0.20 + t * 0.75);
        float waveB = sin(p.y * 0.51 - p.x * 0.15 - t * 0.55);
        vec3 normal = normalize(vec3(
          (waveA * 0.034 + waveB * 0.028),
          1.0,
          (waveB * 0.038 - waveA * 0.024)
        ));
        vec3 viewDir = normalize(cameraPosition - vWorld);
        float fresnel = pow(1.0 - max(dot(normal, viewDir), 0.0), 3.1);
        float bands = 0.5 + 0.5 * waveA * waveB;
        vec3 color = mix(uDeep, uMid, 0.34 + bands * 0.29);
        color = mix(color, uBright, smoothstep(0.76, 0.98, bands) * 0.12);
        color = mix(color, uSky, clamp(fresnel * 0.21 + 0.025, 0.0, 0.3));
        vec3 halfVec = normalize(viewDir + normalize(uSunDir));
        float spec = pow(max(dot(normal, halfVec), 0.0), 140.0);
        float sparkle = pow(max(dot(normal, halfVec), 0.0), 480.0);
        color += uSun * (spec * 0.72 + sparkle * 2.1);

        float glintField = noise(p * vec2(1.15, 0.8) + vec2(t * 0.12, -t * 0.06));
        float glints = smoothstep(0.81, 0.87, glintField) * smoothstep(0.67, 0.92, bands);
        color += uBright * glints * 0.08;

        float distanceToCamera = length(cameraPosition - vWorld);
        float fogAmount = 1.0 - exp(-pow(distanceToCamera * 0.0028, 2.0));
        color = mix(color, uFog, clamp(fogAmount, 0.0, 0.38));
        gl_FragColor = vec4(color, 1.0);
      }
    `,
  });
}

const waterMaterials = [];
function addWaterPlane(width, depth, x, y, z) {
  const material = createWaterMaterial();
  waterMaterials.push(material);
  const mesh = new THREE.Mesh(new THREE.PlaneGeometry(width, depth, 1, 1), material);
  mesh.rotation.x = -Math.PI / 2;
  mesh.position.set(x, y, z);
  mesh.receiveShadow = false;
  scene.add(mesh);
  return mesh;
}

addWaterPlane(210, 170, 0, 1.34, -28);
addWaterPlane(16.0, 6.4, 43.2, 15.69, 12.8);

// Instanced blocks and trees --------------------------------------------------
const leafCubes = [];
const trunkCubes = [];
const leafPalettes = {
  emerald: ["#166d46", "#1f8250", "#2b9758", "#3fac62", "#57ba6a", "#0f5d43"],
  sunlit: ["#509d51", "#6eb458", "#86c45d", "#429047", "#9acf62"],
  autumn: ["#bb5a2e", "#d87a32", "#ed9b3d", "#f5b84d", "#9b472b", "#f0ad45"],
  blossom: ["#cb587d", "#e77b96", "#f397ad", "#ffb3c1", "#b54c74"],
};
const trunkPalette = ["#4d3327", "#5e3d2d", "#6f4933", "#3f2d26"];

function addCylinderTrunk(baseX, baseY, baseZ, height, thickness = 0.7, warm = false) {
  for (let y = 0; y < height; y += 1) {
    trunkCubes.push({
      position: new THREE.Vector3(baseX, baseY + y + 0.5, baseZ),
      scale: new THREE.Vector3(thickness * (1 - y * 0.018), 1.02, thickness * (1 - y * 0.018)),
      color: new THREE.Color(trunkPalette[Math.floor(random() * trunkPalette.length)]),
      warm,
    });
  }
}

function addBroadLeafTree(x, z, baseY, height, paletteName, scale = 1) {
  const warm = paletteName === "autumn" || paletteName === "blossom";
  addCylinderTrunk(x, baseY, z, height, 0.66 * scale, warm);
  const palette = leafPalettes[paletteName];
  const crownY = baseY + height + 0.7;
  const clusters = [
    [0, 0, 0, 2.45],
    [-1.8, -0.4, 0.2, 1.75],
    [1.75, -0.2, 0.15, 1.8],
    [0.1, 0.35, 1.65, 1.7],
    [0.4, 0.1, -1.75, 1.75],
    [-0.9, 2.0, 0.4, 1.6],
    [1.1, 1.65, -0.5, 1.45],
  ];
  for (const [ox, oy, oz, radius] of clusters) {
    const cx = x + ox * scale;
    const cy = crownY + oy * scale;
    const cz = z + oz * scale;
    for (let dx = -3; dx <= 3; dx += 1) {
      for (let dy = -3; dy <= 3; dy += 1) {
        for (let dz = -3; dz <= 3; dz += 1) {
          const dist = Math.sqrt(dx * dx + dy * dy + dz * dz) * 0.82;
          if (dist > radius || hash2(dx * 13 + cx * 3 + dy * 7, dz * 17 + cz + dy * 5) < 0.23) continue;
          const sunKiss = clamp((dx + dy * 0.6 + 2.2) / 5.5);
          const chosen = new THREE.Color(palette[Math.floor(random() * palette.length)]);
          chosen.multiplyScalar(0.76 + sunKiss * 0.34 + random() * 0.08);
          leafCubes.push({
            position: new THREE.Vector3(
              cx + dx * 0.89 * scale + (random() - 0.5) * 0.12,
              cy + dy * 0.88 * scale + (random() - 0.5) * 0.12,
              cz + dz * 0.89 * scale + (random() - 0.5) * 0.12,
            ),
            scale: new THREE.Vector3(0.94 * scale, 0.94 * scale, 0.94 * scale),
            color: chosen,
            warm,
          });
        }
      }
    }
  }
}

function addPineTree(x, z, baseY, height, scale = 1) {
  addCylinderTrunk(x, baseY, z, height, 0.56 * scale, false);
  const palette = leafPalettes.emerald;
  for (let layer = 0; layer < 6; layer += 1) {
    const width = 2.35 - layer * 0.31;
    const y = baseY + height * 0.42 + layer * 0.8 * scale;
    for (let dx = -3; dx <= 3; dx += 1) {
      for (let dz = -3; dz <= 3; dz += 1) {
        const distance = Math.hypot(dx, dz);
        if (distance > width || (distance > width - 0.8 && random() < 0.3)) continue;
        const chosen = new THREE.Color(palette[Math.floor(random() * palette.length)]);
        chosen.multiplyScalar(0.72 + layer * 0.045 + clamp((dx + dz) * 0.04) + random() * 0.08);
        leafCubes.push({
          position: new THREE.Vector3(x + dx * 0.83 * scale, y, z + dz * 0.83 * scale),
          scale: new THREE.Vector3(0.88 * scale, 0.84 * scale, 0.88 * scale),
          color: chosen,
          warm: false,
        });
      }
    }
  }
  leafCubes.push({
    position: new THREE.Vector3(x, baseY + height * 0.42 + 5.4 * scale, z),
    scale: new THREE.Vector3(0.8 * scale, 1.15 * scale, 0.8 * scale),
    color: new THREE.Color("#3e9655"),
    warm: false,
  });
}

function addTree(x, z, height, paletteName, kind = "broad", scale = 1) {
  const baseY = terrainHeight(Math.round(x), Math.round(z));
  if (baseY <= 2) return;
  if (kind === "pine") addPineTree(x, baseY, z, height, scale);
  else addBroadLeafTree(x, baseY, z, height, paletteName, scale);
}

// Hand-placed framing and landmark trees.
addTree(-39, 29, 8.5, "emerald", "broad", 1.42);
addTree(-31, 18, 7.2, "emerald", "broad", 1.14);
addTree(-45, 8, 8.5, "emerald", "pine", 1.2);
addTree(-27, 2, 6.5, "sunlit", "broad", 1.08);
addTree(-34, -12, 8.2, "emerald", "pine", 1.15);
addTree(-21, -22, 6.4, "sunlit", "broad", 1.0);
addTree(29, 27, 8.5, "autumn", "broad", 1.36);
addTree(37, 15, 7.6, "autumn", "broad", 1.12);
addTree(43, 4, 8.8, "emerald", "pine", 1.2);
addTree(41, -13, 7.4, "blossom", "broad", 1.16);
addTree(33, -25, 8.6, "autumn", "broad", 1.1);
addTree(24, -35, 7.6, "emerald", "pine", 1.12);
addTree(17, 31, 6.2, "blossom", "broad", 0.94);

// Procedural forest distribution.
for (let z = -45; z <= 38; z += 6) {
  for (let x = -54; x <= 53; x += 6) {
    const jitteredX = x + (random() - 0.5) * 4.6;
    const jitteredZ = z + (random() - 0.5) * 4.6;
    const rx = riverCenter(jitteredZ);
    const distance = Math.abs(jitteredX - rx);
    if (distance < 11.5) continue;
    if (jitteredX > rx + 12 && jitteredX < rx + 24 && jitteredZ > -18 && jitteredZ < 20) continue;
    if (jitteredZ > -8 && jitteredZ < 12 && distance < 19) continue;
    if (x === 41 && z === 7) continue;
    if (random() > 0.48) continue;
    const h = terrainHeight(Math.round(jitteredX), Math.round(jitteredZ));
    if (h < 4 || h > 26) continue;
    const roll = random();
    if (roll < 0.24) {
      addTree(jitteredX, jitteredZ, 6.2 + random() * 3.4, "emerald", "pine", 0.88 + random() * 0.32);
    } else {
      const paletteName = roll > 0.87 ? "autumn" : roll > 0.79 ? "blossom" : roll > 0.56 ? "sunlit" : "emerald";
      addTree(jitteredX, jitteredZ, 4.7 + random() * 3.0, paletteName, "broad", 0.78 + random() * 0.36);
    }
  }
}

// Small flowers and luminous undergrowth.
for (let i = 0; i < 120; i += 1) {
  const z = lerp(-25, 38, random());
  const rx = riverCenter(z);
  const side = random() > 0.42 ? 1 : -1;
  const x = rx + side * (9 + random() * 22);
  const ix = Math.round(x);
  const iz = Math.round(z);
  const y = terrainHeight(ix, iz);
  if (y < 3 || y > 22) continue;
  if (z > 8 && z < 16 && x > 18 && x < 52) continue;
  const colors = ["#ffd678", "#ffb75e", "#f79cb8", "#fff0c2", "#9fe2ca"];
  const color = colors[Math.floor(random() * colors.length)];
  leafCubes.push({
    position: new THREE.Vector3(x, y + 0.45 + random() * 0.12, z),
    scale: new THREE.Vector3(0.18 + random() * 0.11, 0.5, 0.18 + random() * 0.11),
    color: new THREE.Color("#3c8f54"),
    warm: false,
  });
  leafCubes.push({
    position: new THREE.Vector3(x, y + 0.82 + random() * 0.12, z),
    scale: new THREE.Vector3(0.34, 0.28, 0.34),
    color: new THREE.Color(color),
    warm: false,
  });
}

const leafGeometry = new RoundedBoxGeometry(1, 1, 1, 2, 0.075);
const leafMaterial = new THREE.MeshStandardMaterial({
  color: 0xffffff,
  roughness: 0.81,
  metalness: 0.0,
});
const leafMesh = new THREE.InstancedMesh(leafGeometry, leafMaterial, leafCubes.length);
leafMesh.castShadow = true;
leafMesh.receiveShadow = true;
leafMesh.instanceMatrix.setUsage(THREE.StaticDrawUsage);
const trunkGeometry = new RoundedBoxGeometry(1, 1, 1, 1, 0.06);
const trunkMaterial = new THREE.MeshStandardMaterial({ color: 0xffffff, roughness: 0.95 });
const trunkMesh = new THREE.InstancedMesh(trunkGeometry, trunkMaterial, trunkCubes.length);
trunkMesh.castShadow = true;
trunkMesh.receiveShadow = true;

const tempObject = new THREE.Object3D();
for (let i = 0; i < leafCubes.length; i += 1) {
  const cube = leafCubes[i];
  tempObject.position.copy(cube.position);
  tempObject.rotation.set(0, (hash2(i, 17) - 0.5) * 0.08, 0);
  tempObject.scale.copy(cube.scale);
  tempObject.updateMatrix();
  leafMesh.setMatrixAt(i, tempObject.matrix);
  leafMesh.setColorAt(i, cube.color);
}
for (let i = 0; i < trunkCubes.length; i += 1) {
  const cube = trunkCubes[i];
  tempObject.position.copy(cube.position);
  tempObject.rotation.set(0, (hash2(i, 23) - 0.5) * 0.1, 0);
  tempObject.scale.copy(cube.scale);
  tempObject.updateMatrix();
  trunkMesh.setMatrixAt(i, tempObject.matrix);
  trunkMesh.setColorAt(i, cube.color);
}
leafMesh.instanceMatrix.needsUpdate = true;
leafMesh.instanceColor.needsUpdate = true;
trunkMesh.instanceMatrix.needsUpdate = true;
trunkMesh.instanceColor.needsUpdate = true;
scene.add(leafMesh, trunkMesh);

// Floating island and sky-citadel ---------------------------------------------
const ISLAND_X = 25.5;
const ISLAND_Z = -6;
const ISLAND_TOP = 33.5;
const islandBlocks = [];
const islandVines = [];

function addIslandBlock(x, y, z, color, scale = 0.98) {
  islandBlocks.push({
    position: new THREE.Vector3(x, y, z),
    scale: new THREE.Vector3(scale, scale, scale),
    color: new THREE.Color(color),
    rotation: 0,
  });
}

function createFloatingIsland(cx, topY, cz, rx, rz, seed = 1, detailed = true) {
  for (let dx = -Math.ceil(rx); dx <= Math.ceil(rx); dx += 1) {
    for (let dz = -Math.ceil(rz); dz <= Math.ceil(rz); dz += 1) {
      const angle = Math.atan2(dz / rz, dx / rx);
      const wobble = 1 + 0.08 * Math.sin(angle * 5 + seed * 2.3) + 0.05 * Math.sin(angle * 9 - seed);
      const r2 = (dx * dx) / (rx * rx) + (dz * dz) / (rz * rz);
      if (r2 > wobble) continue;
      const t = 1 - Math.min(1, r2 / wobble);
      const noise = fbm(dx * 0.31 + seed * 3, dz * 0.31 - seed * 4, 3);
      const depth = Math.max(1, Math.round(1 + Math.pow(t, 0.62) * (detailed ? 8.5 : 4.8) + noise * 2.4));
      for (let d = 0; d < depth; d += 1) {
        let color;
        if (d === 0) {
          color = chooseColor(palette.grass, dx + seed, dz - seed, seed).multiplyScalar(0.92 + noise * 0.3);
        } else if (d < 3) {
          color = chooseColor(palette.dirt, dx + seed, dz + d, d);
        } else {
          color = chooseColor(palette.stone, dx - d, dz + seed, d).multiplyScalar(0.85 + (1 - t) * 0.18);
          if (d > 4 && hash2(dx * 17 + d * 3 + seed, dz * 11 - seed) > 0.91) {
            color = new THREE.Color(random() > 0.55 ? "#8fc8bb" : "#c9ad69");
          }
        }
            addIslandBlock(cx + dx, topY - 0.5 - d, cz + dz, color);
      }
    }
  }
}

createFloatingIsland(ISLAND_X, ISLAND_TOP, ISLAND_Z, 9.2, 5.8, 4.2, true);
createFloatingIsland(12.6, 27.5, -13.5, 2.6, 1.9, 8.4, false);
createFloatingIsland(38.2, 30.5, -0.5, 2.2, 1.6, 3.1, false);
createFloatingIsland(34.2, 42.5, -17.5, 1.7, 1.4, 5.2, false);

// Hanging roots, vines and glow moss beneath the main island.
for (let i = 0; i < 44; i += 1) {
  const angle = random() * TAU;
  const radial = 0.62 + random() * 0.3;
  const x = ISLAND_X + Math.cos(angle) * 9.2 * radial;
  const z = ISLAND_Z + Math.sin(angle) * 5.8 * radial;
  const groundY = ISLAND_TOP - 0.3;
  const length = 2 + Math.floor(random() * 7);
  const colorSet = random() > 0.72 ? ["#77d39c", "#50b889", "#38a18a"] : ["#236a48", "#2f8050", "#1b5d43"];
  for (let k = 0; k < length; k += 1) {
    if (hash2(i * 3 + k, angle * 10) < 0.12) continue;
    islandVines.push({
      position: new THREE.Vector3(x + Math.sin(k * 0.8 + i) * 0.12, groundY - k * 0.68 + 0.1, z),
      scale: new THREE.Vector3(0.34 + random() * 0.13, 0.62, 0.34 + random() * 0.13),
      color: new THREE.Color(colorSet[Math.floor(random() * colorSet.length)]),
    });
  }
}

// Ruined arch on the floating island.
const ruinBlocks = [];
const ruinStone = ["#6f8582", "#82958d", "#9ca69a", "#566c70", "#b5a784", "#c6b37e"];
const ruinMoss = ["#347c55", "#479667", "#286647", "#68a96c"];
function addRuinBlock(x, y, z, scale = 0.96, gold = false) {
  let color = chooseColor(ruinStone, x * 3 + y, z * 5 - y, 3);
  if (!gold && hash2(x * 5 + y * 2, z * 3 - y * 7) > 0.74) {
    color = chooseColor(ruinMoss, x, z, y);
  }
  if (gold) color = new THREE.Color(hash2(x, y) > 0.5 ? "#d7b46f" : "#b18c56");
  ruinBlocks.push({
    position: new THREE.Vector3(x, y, z),
    scale: new THREE.Vector3(scale, scale, scale),
    color,
  });
}

const GROUND = ISLAND_TOP;
const ARCH_Z = ISLAND_Z - 1.2;

// Two broad sandstone-and-slate towers carry a stepped ceremonial lintel.
for (const side of [-1, 1]) {
  const pillarX = ISLAND_X + side * 5.2;
  for (let y = 0; y < 11; y += 1) {
    for (const ox of [-0.84, 0, 0.84]) {
      for (const oz of [-0.56, 0.56]) {
        if (y > 0 && hash2(ox * 13 + y, oz * 7 + side) > 0.91) continue;
        addRuinBlock(pillarX + ox, GROUND + 0.45 + y * 0.94, ARCH_Z + oz, 0.98, y === 4 || y === 9);
      }
    }
  }
  // Heavy plinth and glowing pillar crown.
  for (const ox of [-1.2, -0.4, 0.4, 1.2]) {
    for (const oz of [-0.86, 0, 0.86]) {
      if (Math.abs(ox) + Math.abs(oz) > 2.05) continue;
      addRuinBlock(pillarX + ox, GROUND + 0.22, ARCH_Z + oz, 0.94, Math.abs(ox) < 0.5);
    }
  }
  addRuinBlock(pillarX, GROUND + 10.95, ARCH_Z - 0.56, 0.88, true);
  addRuinBlock(pillarX, GROUND + 10.95, ARCH_Z + 0.56, 0.88, true);
  addRuinBlock(pillarX + side * 1.28, GROUND + 9.55, ARCH_Z + 0.22, 0.78);
}

// Layered lintel with a central crown. Its silhouette is deliberately open and architectural.
for (let dx = -6; dx <= 6; dx += 1) {
  const x = ISLAND_X + dx;
  for (const dz of [-0.58, 0.58]) {
    addRuinBlock(x, GROUND + 10.55, ARCH_Z + dz, 1.04, Math.abs(dx) === 6 || dx === 0);
    if (Math.abs(dx) <= 4) {
      addRuinBlock(x, GROUND + 11.48, ARCH_Z + dz, 0.96, Math.abs(dx) === 4);
    }
  }
}
addRuinBlock(ISLAND_X, GROUND + 12.34, ARCH_Z, 1.12, true);
for (const side of [-1, 1]) {
  addRuinBlock(ISLAND_X + side * 2.6, GROUND + 12.24, ARCH_Z, 0.72, true);
  addRuinBlock(ISLAND_X + side * 6.45, GROUND + 9.65, ARCH_Z, 0.72);
}

// Warm-gold inner fillets frame the luminous portal without forming a round shape.
for (const side of [-1, 1]) {
  for (let y = 0; y < 10; y += 1) {
    addRuinBlock(ISLAND_X + side * 3.92, GROUND + 0.95 + y * 0.9, ARCH_Z + 0.82, 0.5, y % 3 === 0);
  }
}
for (let dx = -3; dx <= 3; dx += 1) {
  addRuinBlock(ISLAND_X + dx, GROUND + 9.62, ARCH_Z + 0.82, 0.5, Math.abs(dx) === 3);
}

// A broken side spire gives the island an asymmetric, habitable silhouette.
for (let y = 0; y < 6; y += 1) {
  for (const [ox, oz] of [[0, 0], [0.56, 0], [0, 0.56], [0.56, 0.56]]) {
    if (y > 2 && hash2(ox * 4, -oz * 7 + y) > 0.67) continue;
    addRuinBlock(ISLAND_X + 7.35 + ox, GROUND + 0.45 + y, ISLAND_Z + 2.4 + oz, 0.8);
  }
}
addRuinBlock(ISLAND_X + 7.63, GROUND + 6.62, ISLAND_Z + 2.68, 0.52, true);

for (let i = 0; i < 12; i += 1) {
  const dx = (random() - 0.5) * 13;
  const dz = (random() - 0.5) * 8;
  addRuinBlock(ISLAND_X + dx, GROUND + 0.12, ISLAND_Z + dz, 0.42 + random() * 0.22);
}

const blockTexture = grainTexture.clone();
blockTexture.needsUpdate = true;
const floatingGeometry = new THREE.BoxGeometry(1, 1, 1);
const floatingMaterial = new THREE.MeshStandardMaterial({
  map: blockTexture,
  color: 0xffffff,
  roughness: 0.88,
  metalness: 0.01,
});
const allFloatingBlocks = [...islandBlocks, ...ruinBlocks];
const floatingMesh = new THREE.InstancedMesh(floatingGeometry, floatingMaterial, allFloatingBlocks.length);
floatingMesh.castShadow = true;
floatingMesh.receiveShadow = true;
for (let i = 0; i < allFloatingBlocks.length; i += 1) {
  const block = allFloatingBlocks[i];
  tempObject.position.copy(block.position);
  tempObject.rotation.set(0, 0, 0);
  tempObject.scale.copy(block.scale);
  tempObject.updateMatrix();
  floatingMesh.setMatrixAt(i, tempObject.matrix);
  floatingMesh.setColorAt(i, block.color);
}
floatingMesh.instanceMatrix.needsUpdate = true;
floatingMesh.instanceColor.needsUpdate = true;
scene.add(floatingMesh);

const vineGeometry = new RoundedBoxGeometry(1, 1, 1, 1, 0.11);
const vineMaterial = new THREE.MeshStandardMaterial({ color: 0xffffff, roughness: 0.85 });
const vineMesh = new THREE.InstancedMesh(vineGeometry, vineMaterial, islandVines.length);
vineMesh.castShadow = true;
for (let i = 0; i < islandVines.length; i += 1) {
  const cube = islandVines[i];
  tempObject.position.copy(cube.position);
  tempObject.rotation.set(0, (hash2(i, 6) - 0.5) * 0.5, 0);
  tempObject.scale.copy(cube.scale);
  tempObject.updateMatrix();
  vineMesh.setMatrixAt(i, tempObject.matrix);
  vineMesh.setColorAt(i, cube.color);
}
vineMesh.instanceMatrix.needsUpdate = true;
vineMesh.instanceColor.needsUpdate = true;
scene.add(vineMesh);

// Tiny trees on the floating island.
const satelliteLeafStart = leafCubes.length;
addBroadLeafTree(ISLAND_X + 7.0, ISLAND_Z - 2.9, GROUND, 3.2, "blossom", 0.56);
// Shift the just-added cubes from coordinates treated as terrain Y to island surface.
for (let i = satelliteLeafStart; i < leafCubes.length; i += 1) {
  const cube = leafCubes[i];
  // addBroadLeafTree expects baseY directly; only trunk was pushed separately, leaves already correct.
  cube.color.multiplyScalar(1.06);
}
for (let i = 0; i < 44; i += 1) {
  const angle = random() * TAU;
  const radius = 0.45 + random() * 0.44;
  const dx = Math.cos(angle) * 8.1 * radius;
  const dz = Math.sin(angle) * 5.0 * radius;
  const x = ISLAND_X + dx;
  const z = ISLAND_Z + dz;
  if (Math.abs(x - ISLAND_X) < 8.1 && z > ISLAND_Z - 5.2 && z < ISLAND_Z + 3.0) continue;
  const paletteName = random() > 0.8 ? "blossom" : random() > 0.5 ? "sunlit" : "emerald";
  const colors = leafPalettes[paletteName];
  leafCubes.push({
    position: new THREE.Vector3(x, 34 + random() * 0.25, z),
    scale: new THREE.Vector3(0.28 + random() * 0.24, 0.34 + random() * 0.6, 0.28 + random() * 0.24),
    color: new THREE.Color(colors[Math.floor(random() * colors.length)]),
    warm: paletteName === "autumn" || paletteName === "blossom",
  });
}

// Rebuild tree instances because island foliage was appended.
scene.remove(leafMesh, trunkMesh);

function buildCubeInstances(geometry, material, cubes, rotationVariance = 0.08) {
  const mesh = new THREE.InstancedMesh(geometry, material, cubes.length);
  mesh.castShadow = true;
  mesh.receiveShadow = true;
  for (let i = 0; i < cubes.length; i += 1) {
    const cube = cubes[i];
    tempObject.position.copy(cube.position);
    tempObject.rotation.set(0, (hash2(i, 17) - 0.5) * rotationVariance, 0);
    tempObject.scale.copy(cube.scale);
    tempObject.updateMatrix();
    mesh.setMatrixAt(i, tempObject.matrix);
    mesh.setColorAt(i, cube.color);
  }
  mesh.instanceMatrix.needsUpdate = true;
  mesh.instanceColor.needsUpdate = true;
  return mesh;
}

const coolLeafCubes = leafCubes.filter((cube) => !cube.warm);
const warmLeafCubes = leafCubes.filter((cube) => cube.warm);
const coolTrunkCubes = trunkCubes.filter((cube) => !cube.warm);
const warmTrunkCubes = trunkCubes.filter((cube) => cube.warm);
const coolLeafMesh = buildCubeInstances(leafGeometry, leafMaterial, coolLeafCubes);
const warmLeafMesh = buildCubeInstances(leafGeometry, leafMaterial, warmLeafCubes);
const coolTrunkMesh = buildCubeInstances(trunkGeometry, trunkMaterial, coolTrunkCubes);
const warmTrunkMesh = buildCubeInstances(trunkGeometry, trunkMaterial, warmTrunkCubes);
scene.add(coolLeafMesh, warmLeafMesh, coolTrunkMesh, warmTrunkMesh);

// Portal energy ---------------------------------------------------------------
const portalMaterial = new THREE.ShaderMaterial({
  transparent: true,
  depthWrite: false,
  side: THREE.DoubleSide,
  uniforms: {
    uTime: { value: 0 },
    uCyan: { value: new THREE.Color("#25d8ca") },
    uGold: { value: new THREE.Color("#ffb65c") },
    uViolet: { value: new THREE.Color("#3889ed") },
  },
  vertexShader: `
    varying vec2 vUv;
    void main() {
      vUv = uv;
      gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
    }
  `,
  fragmentShader: `
    precision highp float;
    varying vec2 vUv;
    uniform float uTime;
    uniform vec3 uCyan;
    uniform vec3 uGold;
    uniform vec3 uViolet;
    float hash(vec2 p) { return fract(sin(dot(p, vec2(41.7, 289.3))) * 43758.5453); }
    float noise(vec2 p) {
      vec2 i = floor(p), f = fract(p);
      f = f * f * (3.0 - 2.0 * f);
      return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x),
                 mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
    }
    void main() {
      float edgeX = smoothstep(0.02, 0.13, vUv.x) * smoothstep(0.98, 0.87, vUv.x);
      float edgeY = smoothstep(0.015, 0.10, vUv.y) * smoothstep(0.985, 0.91, vUv.y);
      float edge = edgeX * edgeY;
      float curtain = 0.5 + 0.5 * sin(vUv.y * 9.0 - uTime * 0.8 + sin(vUv.x * 7.0 + uTime * 0.3));
      vec2 flow = vec2(vUv.x * 3.2, vUv.y * 6.8 - uTime * 0.36);
      float n = noise(flow) * 0.62 + noise(flow * vec2(1.9, 0.74) + 4.7) * 0.38;
      float ribbons = smoothstep(0.38, 0.82, n + curtain * 0.22);
      float centerGlow = exp(-pow((vUv.x - 0.5) * 2.4, 2.0)) * (0.36 + 0.64 * vUv.y);
      vec3 color = mix(uViolet, uCyan, smoothstep(0.12, 0.82, vUv.y * 0.64 + n * 0.36));
      color = mix(color, uGold, smoothstep(0.48, 0.86, ribbons + vUv.y * 0.16));
      color += vec3(0.18, 0.12, 0.06) * centerGlow;
      color *= 0.7 + centerGlow * 0.42 + ribbons * 0.22;
      float alpha = edge * (0.84 + ribbons * 0.10 + centerGlow * 0.04);
      gl_FragColor = vec4(color, alpha);
    }
  `,
});
const portal = new THREE.Mesh(new THREE.PlaneGeometry(7.45, 8.65, 1, 1), portalMaterial);
portal.position.set(ISLAND_X, GROUND + 4.9, ARCH_Z + 0.72);
scene.add(portal);

const portalLight = new THREE.PointLight(0x75ffe9, 58, 27, 2);
portalLight.position.set(ISLAND_X, GROUND + 4.7, ARCH_Z + 3.0);
scene.add(portalLight);
const portalLightWarm = new THREE.PointLight(0xffb968, 34, 21, 2);
portalLightWarm.position.set(ISLAND_X, GROUND + 12.2, ARCH_Z + 1.6);
scene.add(portalLightWarm);

// Glowing lanterns and crystal accents.
const glowPoints = [
  [ISLAND_X - 5.2, GROUND + 6.2, ARCH_Z + 1.26, 0xffba69],
  [ISLAND_X + 5.2, GROUND + 6.2, ARCH_Z + 1.26, 0xffba69],
  [ISLAND_X, GROUND + 12.55, ARCH_Z + 0.45, 0xffd07a],
  [ISLAND_X + 7.63, GROUND + 6.95, ISLAND_Z + 2.68, 0x7fffe0],
  [12.6, 29.1, -13.2, 0x78ffe3],
  [38.2, 32.2, -0.2, 0xffc56e],
];
const glowMaterial = new THREE.MeshStandardMaterial({
  color: 0xffe0a6,
  emissive: 0xffb05e,
  emissiveIntensity: 3.2,
  roughness: 0.35,
});
const glowGeometry = new RoundedBoxGeometry(0.46, 0.64, 0.46, 2, 0.08);
for (const [x, y, z, color] of glowPoints) {
  const material = glowMaterial.clone();
  material.color.set(color);
  material.emissive.set(color);
  const lantern = new THREE.Mesh(glowGeometry, material);
  lantern.position.set(x, y, z);
  scene.add(lantern);
  const light = new THREE.PointLight(color, 16, 12, 2);
  light.position.set(x, y, z + 0.6);
  scene.add(light);
}

// Waterfalls -----------------------------------------------------------------
function createWaterfallMaterial(tint = "#d8fff7") {
  return new THREE.ShaderMaterial({
    transparent: true,
    depthWrite: false,
    side: THREE.DoubleSide,
    blending: THREE.NormalBlending,
    uniforms: {
      uTime: { value: 0 },
      uTint: { value: new THREE.Color(tint) },
      uDeep: { value: new THREE.Color("#087d9b") },
      uFoam: { value: new THREE.Color("#e9fff8") },
    },
    vertexShader: `
      varying vec2 vUv;
      uniform float uTime;
      void main() {
        vUv = uv;
        vec3 p = position;
        p.x += sin(uv.y * 12.0 + uTime * 1.8) * 0.045 * (1.0 + uv.y * 2.5);
        gl_Position = projectionMatrix * modelViewMatrix * vec4(p, 1.0);
      }
    `,
    fragmentShader: `
      precision highp float;
      varying vec2 vUv;
      uniform float uTime;
      uniform vec3 uTint;
      uniform vec3 uDeep;
      uniform vec3 uFoam;
      float hash(vec2 p) { return fract(sin(dot(p, vec2(41.7, 289.3))) * 43758.5453); }
      float noise(vec2 p) {
        vec2 i = floor(p), f = fract(p);
        f = f * f * (3.0 - 2.0 * f);
        return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x),
                   mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
      }
      void main() {
        float edge = smoothstep(0.0, 0.13, vUv.x) * smoothstep(1.0, 0.87, vUv.x);
        vec2 flowUv = vec2(vUv.x * 5.5, vUv.y * 14.0 - uTime * 2.2);
        float flow = noise(flowUv) * 0.58 + noise(flowUv * vec2(2.2, 0.72) + 7.3) * 0.42;
        float streaks = smoothstep(0.34, 0.79, flow);
        float verticalLines = smoothstep(0.44, 0.9, noise(vec2(vUv.x * 19.0, vUv.y * 2.0 - uTime * 0.6)));
        float fall = pow(vUv.y, 0.55);
        vec3 color = mix(uDeep, uTint, 0.34 + streaks * 0.58 + verticalLines * 0.18);
        color = mix(color, uFoam, smoothstep(0.74, 0.96, flow) * 0.66 + pow(1.0 - vUv.y, 4.0) * 0.36);
        float alpha = edge * (0.51 + streaks * 0.38 + fall * 0.06);
        color *= 1.15 + streaks * 0.42;
        gl_FragColor = vec4(color, alpha);
      }
    `,
  });
}

const waterfallMaterials = [];
function addWaterfall({ x, y, z, width, height, rotationY = 0, tint = "#d8fff7", offset = 0 }) {
  const material = createWaterfallMaterial(tint);
  waterfallMaterials.push(material);
  const geometry = new THREE.PlaneGeometry(width, height, 12, 40);
  const mesh = new THREE.Mesh(geometry, material);
  mesh.position.set(x, y, z);
  mesh.rotation.y = rotationY;
  mesh.renderOrder = 4;
  scene.add(mesh);
  return mesh;
}

// Sky-island ribbon: front-facing layers spilling from the island's western lip.
addWaterfall({ x: 18.15, y: 17.1, z: -2.25, width: 2.2, height: 31.7, rotationY: 0.035 });
addWaterfall({ x: 18.15, y: 17.15, z: -2.48, width: 3.05, height: 31.1, rotationY: 0.035, tint: "#80e5df", offset: 1 });
addWaterfall({ x: 17.88, y: 17.45, z: -2.06, width: 1.08, height: 30.3, rotationY: -0.015, tint: "#ffffff", offset: 2 });

// Eastern plateau cascade: lies in the YZ plane and falls into the side canyon.
addWaterfall({ x: 35.08, y: 8.6, z: 12.8, width: 5.6, height: 14.4, rotationY: Math.PI / 2 });
addWaterfall({ x: 34.9, y: 8.55, z: 12.8, width: 6.7, height: 13.8, rotationY: Math.PI / 2, tint: "#7fd9dc", offset: 2 });
addWaterfall({ x: 34.76, y: 8.35, z: 12.6, width: 2.5, height: 13.1, rotationY: Math.PI / 2, tint: "#f2fffb", offset: 4 });

// Small feeder thread on the main island's left edge.
addWaterfall({ x: 19.4, y: 30.45, z: -8.2, width: 0.7, height: 5.8, rotationY: -0.15, tint: "#bcfaf2" });

// Ancient bridge --------------------------------------------------------------
const bridgeBlocks = [];
function addBridgeBlock(x, y, z, isMoss = false) {
  const color = chooseColor(isMoss ? ruinMoss : ruinStone, x, z, y);
  bridgeBlocks.push({
    position: new THREE.Vector3(x, y, z),
    scale: new THREE.Vector3(1.02, 1.02, 1.02),
    color,
  });
}
const BRIDGE_Z = -28.5;
const bridgeCenter = riverCenter(BRIDGE_Z);
for (let dx = -11; dx <= 11; dx += 1) {
  const x = bridgeCenter + dx;
  const arch = Math.cos((dx / 11) * Math.PI * 0.5);
  const deckY = 7.4 + (1 - arch) * 0.45;
  for (const dz of [-1.0, 0, 1.0]) {
    addBridgeBlock(x, deckY, BRIDGE_Z + dz, hash2(x, dz) > 0.78);
  }
  if (Math.abs(dx) <= 10) {
    const undersideDepth = Math.floor(Math.pow(Math.abs(dx) / 11, 1.3) * 3.6);
    for (let y = 1; y <= undersideDepth; y += 1) {
      addBridgeBlock(x, deckY - y, BRIDGE_Z, hash2(x + y, 4) > 0.82);
    }
  }
  if ((dx + 11) % 2 === 0) {
    addBridgeBlock(x, deckY + 0.75, BRIDGE_Z - 1.16, false);
    addBridgeBlock(x, deckY + 0.75, BRIDGE_Z + 1.16, false);
  }
}
for (const side of [-1, 1]) {
  for (let y = 0; y < 7; y += 1) {
    addBridgeBlock(bridgeCenter + side * 10.1, 2.2 + y, BRIDGE_Z - 1.3, y > 4);
    addBridgeBlock(bridgeCenter + side * 10.1, 2.2 + y, BRIDGE_Z + 1.3, y > 4);
  }
}
const bridgeMesh = new THREE.InstancedMesh(floatingGeometry, floatingMaterial, bridgeBlocks.length);
bridgeMesh.castShadow = true;
bridgeMesh.receiveShadow = true;
for (let i = 0; i < bridgeBlocks.length; i += 1) {
  const block = bridgeBlocks[i];
  tempObject.position.copy(block.position);
  tempObject.rotation.set(0, 0, 0);
  tempObject.scale.copy(block.scale);
  tempObject.updateMatrix();
  bridgeMesh.setMatrixAt(i, tempObject.matrix);
  bridgeMesh.setColorAt(i, block.color);
}
bridgeMesh.instanceMatrix.needsUpdate = true;
bridgeMesh.instanceColor.needsUpdate = true;
scene.add(bridgeMesh);

// Watchtower on the eastern plateau.
const towerX = 43.5;
const towerZ = 5;
const towerY = terrainHeight(Math.round(towerX), Math.round(towerZ));
for (let y = 0; y < 10; y += 1) {
  const radius = 2.35;
  for (let dx = -3; dx <= 3; dx += 1) {
    for (let dz = -3; dz <= 3; dz += 1) {
      const distance = Math.hypot(dx, dz);
      if (distance > radius || distance < radius - 1.05) continue;
      if (dx === 0 && dz > 0 && y > 4 && y < 8) continue;
      if (y === 9 && (dx + dz) % 2 !== 0) continue;
      if (y > 7 && hash2(dx * 7 + y, dz * 9 + 2) > 0.72) continue;
      const color = chooseColor(hash2(dx + y, dz - y) > 0.76 ? ruinMoss : ruinStone, dx + y, dz, 5);
      addIslandBlock(towerX + dx, towerY + 0.5 + y, towerZ + dz, color, 0.96);
    }
  }
}
// Add the watchtower blocks in their own mesh (the main island mesh was already built).
const towerCandidates = islandBlocks.filter((block) => block.position.x >= 39 && block.position.z >= 0);
if (towerCandidates.length > 0) {
  const towerMesh = new THREE.InstancedMesh(floatingGeometry, floatingMaterial, towerCandidates.length);
  towerMesh.castShadow = true;
  towerMesh.receiveShadow = true;
  for (let i = 0; i < towerCandidates.length; i += 1) {
    const block = towerCandidates[i];
    tempObject.position.copy(block.position);
    tempObject.rotation.set(0, 0, 0);
    tempObject.scale.copy(block.scale);
    tempObject.updateMatrix();
    towerMesh.setMatrixAt(i, tempObject.matrix);
    towerMesh.setColorAt(i, block.color);
  }
  towerMesh.instanceMatrix.needsUpdate = true;
  towerMesh.instanceColor.needsUpdate = true;
  scene.add(towerMesh);
}
const towerBeacon = new THREE.Mesh(glowGeometry, glowMaterial.clone());
towerBeacon.material.color.set("#ffc875");
towerBeacon.material.emissive.set("#ff9f45");
towerBeacon.position.set(towerX, towerY + 11.1, towerZ);
towerBeacon.scale.set(1.1, 1.35, 1.1);
scene.add(towerBeacon);
const towerLight = new THREE.PointLight(0xffb45f, 26, 18, 2);
towerLight.position.set(towerX, towerY + 11, towerZ + 1);
scene.add(towerLight);

// Theme-only scenery layers ---------------------------------------------------
const frostLayer = new THREE.Group();
const redrockLayer = new THREE.Group();
frostLayer.visible = false;
redrockLayer.visible = false;
scene.add(frostLayer, redrockLayer);

// Frost: snow fields, frost-laden conifers, and luminous ice shards.
const snowCubes = [];
const frostLeafCubes = [];
const frostTrunkCubes = [];
const frostSnowPalette = ["#eefcff", "#d6f4fb", "#c2e8f3", "#b5dfee"];

for (let ix = Math.floor(-72 / TERRAIN_CELL); ix <= Math.floor(66 / TERRAIN_CELL); ix += 1) {
  for (let iz = Math.floor(-78 / TERRAIN_CELL); iz <= Math.floor(39 / TERRAIN_CELL); iz += 1) {
    const x = (ix + 0.5) * TERRAIN_CELL;
    const z = (iz + 0.5) * TERRAIN_CELL;
    if (z > 7.5 && z < 16.5 && x > 17) continue;
    const h = terrainHeight(x, z);
    if (h < 9) continue;
    const drift = fbm(x * 0.075 + 5.1, z * 0.075 - 2.4, 3);
    if (drift < 0.37 || hash2(ix + 7, iz - 3) < 0.19) continue;
    snowCubes.push({
      position: new THREE.Vector3(x, h + 0.15, z),
      scale: new THREE.Vector3(TERRAIN_CELL * 0.98, 0.34 + drift * 0.38, TERRAIN_CELL * 0.98),
      color: new THREE.Color(frostSnowPalette[Math.floor(random() * frostSnowPalette.length)]),
    });
  }
}

for (let i = 0; i < 54; i += 1) {
  const angle = random() * TAU;
  const radius = Math.sqrt(random()) * 0.92;
  const x = ISLAND_X + Math.cos(angle) * 8.7 * radius;
  const z = ISLAND_Z + Math.sin(angle) * 5.35 * radius;
  if (Math.abs(x - ISLAND_X) < 6.4 && z > ISLAND_Z - 3.0 && z < ISLAND_Z + 2.0) continue;
  snowCubes.push({
    position: new THREE.Vector3(x, GROUND + 0.14, z),
    scale: new THREE.Vector3(1.1 + random() * 1.4, 0.28 + random() * 0.24, 1.1 + random() * 1.4),
    color: new THREE.Color(frostSnowPalette[Math.floor(random() * frostSnowPalette.length)]),
  });
}
for (const [cx, top, cz, rx, rz] of [
  [12.6, 27.5, -13.5, 2.4, 1.7],
  [38.2, 30.5, -0.5, 2.0, 1.45],
  [34.2, 42.5, -17.5, 1.55, 1.25],
]) {
  for (let i = 0; i < 5; i += 1) {
    snowCubes.push({
      position: new THREE.Vector3(cx + (random() - 0.5) * rx * 1.1, top + 0.12, cz + (random() - 0.5) * rz * 1.1),
      scale: new THREE.Vector3(0.9 + random() * 0.9, 0.22, 0.9 + random() * 0.9),
      color: new THREE.Color(frostSnowPalette[Math.floor(random() * frostSnowPalette.length)]),
    });
  }
}

const snowGeometry = new RoundedBoxGeometry(1, 1, 1, 2, 0.07);
const snowMaterial = new THREE.MeshStandardMaterial({ color: 0xffffff, roughness: 0.76, metalness: 0.02 });
const snowMesh = buildCubeInstances(snowGeometry, snowMaterial, snowCubes, 0.02);
frostLayer.add(snowMesh);

function pushFrostPine(x, z, baseY, height, scale = 1) {
  const colors = ["#0b4352", "#115464", "#196573", "#237780", "#2b8587", "#0a3d4d"];
  const trunkColors = ["#263d4a", "#314a55", "#1f3442"];
  for (let y = 0; y < Math.ceil(height); y += 1) {
    frostTrunkCubes.push({
      position: new THREE.Vector3(x, baseY + y + 0.5, z),
      scale: new THREE.Vector3(0.58 * scale, 1.03, 0.58 * scale),
      color: new THREE.Color(trunkColors[Math.floor(random() * trunkColors.length)]),
    });
  }
  for (let layer = 0; layer < 6; layer += 1) {
    const width = 2.42 - layer * 0.31;
    const y = baseY + height * 0.28 + layer * 0.73 * scale;
    for (let dx = -3; dx <= 3; dx += 1) {
      for (let dz = -3; dz <= 3; dz += 1) {
        const distance = Math.hypot(dx, dz);
        if (distance > width || (distance > width - 0.72 && hash2(dx * 7 + layer, dz * 11 - x) < 0.24)) continue;
        const px = x + dx * 0.82 * scale;
        const pz = z + dz * 0.82 * scale;
        frostLeafCubes.push({
          position: new THREE.Vector3(px, y + (hash2(dx + layer, dz) - 0.5) * 0.14, pz),
          scale: new THREE.Vector3(0.88 * scale, 0.82 * scale, 0.88 * scale),
          color: new THREE.Color(colors[Math.floor(random() * colors.length)]),
        });
        const snowRoll = hash2(dx * 17 + layer * 5, dz * 13 + 3);
        if ((distance > width - 1.05 && snowRoll > 0.32) || snowRoll > 0.68) {
          frostLeafCubes.push({
            position: new THREE.Vector3(px, y + 0.41 * scale, pz),
            scale: new THREE.Vector3(0.88 * scale, 0.3 * scale, 0.88 * scale),
            color: new THREE.Color(frostSnowPalette[Math.floor(random() * frostSnowPalette.length)]),
          });
        }
      }
    }
  }
  frostLeafCubes.push({
    position: new THREE.Vector3(x, baseY + height * 0.28 + 5.55 * scale, z),
    scale: new THREE.Vector3(0.72 * scale, 1.08 * scale, 0.72 * scale),
    color: new THREE.Color("#1b6772"),
  });
  frostLeafCubes.push({
    position: new THREE.Vector3(x, baseY + height * 0.28 + 6.18 * scale, z),
    scale: new THREE.Vector3(0.82 * scale, 0.36 * scale, 0.82 * scale),
    color: new THREE.Color("#e7faff"),
  });
}

function addTerrainFrostPine(x, z, height, scale = 1) {
  if (z > 8 && z < 16 && x > 17) return;
  const baseY = terrainHeight(x, z);
  if (baseY < 4 || baseY > 26) return;
  pushFrostPine(x, z, baseY, height, scale);
}

const frostPineSpots = [
  [-41, 29, 8.2, 1.34],
  [-34, 18, 7.2, 1.12],
  [-27, 24, 7.6, 1.15],
  [-48, 5, 8.8, 1.24],
  [-30, -8, 7.4, 1.12],
  [-37, -20, 8.5, 1.2],
  [-23, -29, 7.3, 1.08],
  [-14, 21, 6.2, 0.95],
  [-8, 32, 5.8, 0.9],
  [18, 31, 6.2, 1.0],
  [31, 28, 8.0, 1.2],
  [38, 15, 8.2, 1.18],
  [46, 9, 8.8, 1.22],
  [41, -10, 8.0, 1.16],
  [35, -25, 8.7, 1.18],
  [27, -37, 8.2, 1.14],
  [12, -38, 7.4, 1.06],
  [-15, -37, 8.2, 1.16],
  [-54, 18, 9.0, 1.28],
  [5, 23, 5.5, 0.86],
  [-49, 30, 9.2, 1.38],
  [35, 27, 8.8, 1.34],
];
for (const [x, z, height, scale] of frostPineSpots) addTerrainFrostPine(x, z, height * 1.08, scale * 1.24);
pushFrostPine(ISLAND_X + 7.9, ISLAND_Z - 2.4, GROUND, 4.1, 0.82);
pushFrostPine(ISLAND_X - 8.8, ISLAND_Z + 0.45, GROUND, 3.9, 0.78);
pushFrostPine(ISLAND_X + 8.75, ISLAND_Z + 1.35, GROUND, 5.2, 0.96);
pushFrostPine(12.6, -13.5, 27.5, 4.0, 0.86);
pushFrostPine(38.2, -0.5, 30.5, 3.2, 0.62);
pushFrostPine(34.2, -17.5, 42.5, 3.1, 0.58);

const frostLeafMaterial = new THREE.MeshStandardMaterial({ color: 0xffffff, roughness: 0.83 });
const frostLeafMesh = buildCubeInstances(leafGeometry, frostLeafMaterial, frostLeafCubes);
const frostTrunkMesh = buildCubeInstances(trunkGeometry, trunkMaterial, frostTrunkCubes);
frostLayer.add(frostLeafMesh, frostTrunkMesh);

const iceCrystalSpecs = [];
const crystalBaseColors = ["#e8fbff", "#b9edff", "#8cdcf5", "#d8f7ff"];
function pushIceCluster(cx, cy, cz, seed, scale = 1, count = 5) {
  for (let i = 0; i < count; i += 1) {
    const angle = (i / count) * TAU + hash2(seed, i) * 0.8;
    const spread = i === 0 ? 0 : (0.55 + hash2(seed + 3, i) * 0.65) * scale;
    const width = (0.55 + hash2(seed + 7, i) * 0.6) * scale;
    const height = (i === 0 ? 4.8 : 2.3 + hash2(seed + 11, i) * 2.1) * scale;
    iceCrystalSpecs.push({
      position: new THREE.Vector3(cx + Math.cos(angle) * spread, cy + height * 0.43, cz + Math.sin(angle) * spread),
      scale: new THREE.Vector3(width, height, width),
      rotationX: (hash2(seed + 13, i) - 0.5) * 0.28,
      rotationZ: (hash2(seed + 17, i) - 0.5) * 0.28,
      color: new THREE.Color(crystalBaseColors[Math.floor(random() * crystalBaseColors.length)]),
    });
  }
}

pushIceCluster(ISLAND_X - 8.45, GROUND, ISLAND_Z + 1.9, 2.1, 1.15, 6);
pushIceCluster(ISLAND_X + 8.35, GROUND, ISLAND_Z + 1.0, 4.7, 1.04, 5);
pushIceCluster(12.6, 27.5, -13.5, 5.3, 0.82, 4);
pushIceCluster(38.2, 30.5, -0.5, 6.1, 0.74, 4);
pushIceCluster(34.2, 42.5, -17.5, 7.9, 0.64, 4);
for (const [x, z, seed, scale] of [
  [32, 19, 11.2, 1.08],
  [39, 19, 12.4, 0.98],
  [-19, 21, 13.7, 1.04],
  [-27, 12, 14.9, 1.0],
  [-34, 28, 16.1, 1.12],
  [31, -15, 17.6, 0.92],
  [-11, -23, 18.8, 0.95],
]) {
  const y = terrainHeight(x, z);
  if (y > 3) pushIceCluster(x, y, z, seed, scale * 1.2, 5);
}

const crystalGeometry = new THREE.ConeGeometry(0.5, 1, 5, 1, false);
const crystalMaterial = new THREE.MeshStandardMaterial({
  color: 0xffffff,
  emissive: 0x4dbbec,
  emissiveIntensity: 1.55,
  roughness: 0.22,
  metalness: 0.08,
  flatShading: true,
});
const crystalMesh = new THREE.InstancedMesh(crystalGeometry, crystalMaterial, iceCrystalSpecs.length);
crystalMesh.castShadow = true;
crystalMesh.receiveShadow = true;
for (let i = 0; i < iceCrystalSpecs.length; i += 1) {
  const crystal = iceCrystalSpecs[i];
  tempObject.position.copy(crystal.position);
  tempObject.rotation.set(crystal.rotationX, hash2(i, 4) * TAU, crystal.rotationZ);
  tempObject.scale.copy(crystal.scale);
  tempObject.updateMatrix();
  crystalMesh.setMatrixAt(i, tempObject.matrix);
  crystalMesh.setColorAt(i, crystal.color);
}
crystalMesh.instanceMatrix.needsUpdate = true;
crystalMesh.instanceColor.needsUpdate = true;
frostLayer.add(crystalMesh);

const frostCrystalLightA = new THREE.PointLight(0x73dfff, 30, 19, 2);
frostCrystalLightA.position.set(ISLAND_X - 8.2, GROUND + 3.1, ISLAND_Z + 2.0);
const frostCrystalLightB = new THREE.PointLight(0x68d8ff, 18, 18, 2);
frostCrystalLightB.position.set(-26, terrainHeight(-27, 12) + 4.5, 12);
frostLayer.add(frostCrystalLightA, frostCrystalLightB);

// Red rock: recolor every tree as autumn foliage, then sculpt stepped sandstone mesas.
const redrockLeafCubes = leafCubes.map((cube, index) => {
  const autumnColors = ["#9d3d25", "#b84a29", "#cf5f2c", "#de762f", "#e99738", "#f1b34b", "#7f3422", "#d16536"];
  const color = new THREE.Color(autumnColors[Math.floor(hash2(index * 1.7, 12.4) * autumnColors.length)]);
  color.multiplyScalar(0.82 + hash2(index * 3.1, 7.7) * 0.34);
  return {
    position: cube.position.clone(),
    scale: cube.scale.clone(),
    color,
  };
});
const redrockLeafMesh = buildCubeInstances(leafGeometry, leafMaterial, redrockLeafCubes);
redrockLayer.add(redrockLeafMesh);

const mesaBlocks = [];
const mesaPalette = [
  "#6a2f2a",
  "#83372c",
  "#9c4331",
  "#b45336",
  "#cb6941",
  "#dc8250",
  "#e99f66",
  "#f0b87c",
  "#7a392f",
];

function addMesa(cx, cz, rx, rz, layers, seed, layerHeight = 1.4, blockSize = 2.5) {
  const baseY = terrainHeight(cx, cz) - layerHeight * 0.82;
  for (let layer = 0; layer < layers; layer += 1) {
    const t = layer / Math.max(1, layers - 1);
    const taper = t < 0.7 ? 1 - t * 0.08 : 0.944 - (t - 0.7) * 0.72;
    const rxLayer = rx * taper * (1 + 0.045 * Math.sin(layer * 1.3 + seed));
    const rzLayer = rz * taper * (1 + 0.045 * Math.cos(layer * 1.1 - seed));
    const nx = Math.ceil(rxLayer / blockSize);
    const nz = Math.ceil(rzLayer / blockSize);
    for (let ix = -nx; ix <= nx; ix += 1) {
      for (let iz = -nz; iz <= nz; iz += 1) {
        const px = ix * blockSize;
        const pz = iz * blockSize;
        const angle = Math.atan2(pz / rzLayer, px / rxLayer);
        const wobble = 1 + 0.085 * Math.sin(angle * 3 + seed) + 0.045 * Math.sin(angle * 7 - seed * 1.7);
        const r2 = (px * px) / (rxLayer * rxLayer) + (pz * pz) / (rzLayer * rzLayer);
        if (r2 > wobble) continue;
        const paletteIndex = layer >= layers - 1
          ? 7
          : (Math.floor(layer / 2) + seed) % (mesaPalette.length - 1);
        const color = new THREE.Color(mesaPalette[paletteIndex]);
        color.multiplyScalar(0.86 + hash2(ix + layer * 7 + seed, iz - layer * 3) * 0.24);
        mesaBlocks.push({
          position: new THREE.Vector3(cx + px, baseY + layer * layerHeight + layerHeight * 0.5, cz + pz),
          scale: new THREE.Vector3(blockSize * 1.035, layerHeight * 1.03, blockSize * 1.035),
          color,
        });
      }
    }
  }
  for (let i = 0; i < 16; i += 1) {
    const angle = random() * TAU;
    const radius = 1.02 + random() * 0.36;
    const x = cx + Math.cos(angle) * rx * radius;
    const z = cz + Math.sin(angle) * rz * radius;
    const y = terrainHeight(x, z) + 0.35;
    const size = 0.9 + random() * 1.5;
    const color = new THREE.Color(mesaPalette[Math.floor(random() * 5)]).multiplyScalar(0.82 + random() * 0.25);
    mesaBlocks.push({
      position: new THREE.Vector3(x, y + size * 0.2, z),
      scale: new THREE.Vector3(size, size * 0.62, size),
      color,
    });
  }
}

addMesa(-13, -33, 11.5, 7.8, 11, 2, 1.42, 2.55);
addMesa(45, -29, 11.6, 8.2, 9, 5, 1.42, 2.52);
addMesa(-48, 17, 8.6, 6.4, 7, 7, 1.38, 2.4);
addMesa(40.5, -1.5, 3.7, 3.0, 8, 8, 1.4, 1.7);
addMesa(-21, -36, 3.4, 2.8, 7, 9, 1.34, 1.64);

const mesaMesh = buildCubeInstances(floatingGeometry, floatingMaterial, mesaBlocks, 0.025);
redrockLayer.add(mesaMesh);

// Atmosphere: mist, clouds and light motes ------------------------------------
const mistGroup = new THREE.Group();
scene.add(mistGroup);
function addMistSprite(x, y, z, width, height, color, opacity) {
  const material = new THREE.SpriteMaterial({
    map: mistTexture,
    color,
    transparent: true,
    opacity,
    depthWrite: false,
    fog: true,
    blending: THREE.NormalBlending,
  });
  const sprite = new THREE.Sprite(material);
  sprite.position.set(x, y, z);
  sprite.scale.set(width, height, 1);
  sprite.renderOrder = 3;
  mistGroup.add(sprite);
  return sprite;
}

// Plunge pools
for (let i = 0; i < 9; i += 1) {
  addMistSprite(
    18.2 + (random() - 0.5) * 4.2,
    2.1 + random() * 2.2,
    -1.5 + (random() - 0.5) * 2.8,
    6 + random() * 5,
    3 + random() * 2.6,
    i % 2 ? "#d9fff8" : "#bce8df",
    0.11 + random() * 0.11,
  );
}
for (let i = 0; i < 12; i += 1) {
  addMistSprite(
    32.0 + (random() - 0.5) * 7,
    2.2 + random() * 2.6,
    12 + (random() - 0.5) * 6,
    7 + random() * 7,
    3.5 + random() * 3.2,
    i % 3 === 0 ? "#ffe0b5" : "#ccf5ef",
    0.11 + random() * 0.12,
  );
}
// River haze and lower-valley depth layers.
const hazeSpots = [
  [3, 3.2, 22, 30, 9, "#9fd7d1", 0.035],
  [10, 4.2, 6, 34, 10, "#c8e6db", 0.035],
  [16, 5.2, -16, 42, 13, "#f0d5b2", 0.04],
  [-10, 8.0, -32, 42, 15, "#73b5b1", 0.055],
  [35, 10.5, -32, 48, 16, "#e0b98f", 0.05],
  [8, 12, -55, 64, 19, "#8bb9ad", 0.075],
  [-28, 11, -48, 58, 16, "#76a9a7", 0.065],
];
for (const spot of hazeSpots) addMistSprite(...spot);

// Stylized soft clouds high above the mountain silhouettes.
const cloudSpots = [
  [-65, 48, -115, 66, 25, "#f5d7b4", 0.44],
  [-12, 55, -132, 80, 27, "#ffe2bd", 0.48],
  [53, 58, -124, 86, 30, "#ffd9ae", 0.46],
  [99, 44, -112, 62, 23, "#f3cda4", 0.4],
];
for (const [x, y, z, w, h, color, opacity] of cloudSpots) {
  const material = new THREE.SpriteMaterial({
    map: cloudTexture,
    color,
    transparent: true,
    opacity,
    depthWrite: false,
    fog: false,
  });
  const sprite = new THREE.Sprite(material);
  sprite.position.set(x, y, z);
  sprite.scale.set(w, h, 1);
  sprite.renderOrder = -8;
  scene.add(sprite);
}

// Voxel cloud banks for a subtle block-built identity.
const cloudBlocks = [];
const cloudData = [
  [-28, 46, -68, 7, 2],
  [-20, 47, -68, 4, 1],
  [55, 53, -78, 8, 2],
  [64, 52, -78, 4, 1],
  [20, 63, -105, 9, 2],
];
for (const [cx, cy, cz, span, height] of cloudData) {
  for (let dx = -span; dx <= span; dx += 1) {
    for (let dz = -2; dz <= 2; dz += 1) {
      const distance = Math.abs(dx) / span + Math.abs(dz) / 3;
      if (distance > 1.05 || random() < 0.16) continue;
      const rows = 1 + Math.floor((1 - Math.min(distance, 1)) * height * (0.5 + random() * 0.6));
      for (let dy = 0; dy < rows; dy += 1) {
        cloudBlocks.push({
          position: new THREE.Vector3(cx + dx * 1.25, cy + dy * 0.8, cz + dz * 1.25),
          scale: new THREE.Vector3(1.28, 0.86, 1.28),
          color: new THREE.Color(dy === rows - 1 ? "#ffe2c4" : "#b6c9c6"),
        });
      }
    }
  }
}
const cloudBlockMat = new THREE.MeshStandardMaterial({
  color: 0xffffff,
  roughness: 1,
  transparent: true,
  opacity: 0.82,
  emissive: 0xffbc88,
  emissiveIntensity: 0.23,
});
const cloudBlockMesh = new THREE.InstancedMesh(new RoundedBoxGeometry(1, 1, 1, 2, 0.06), cloudBlockMat, cloudBlocks.length);
for (let i = 0; i < cloudBlocks.length; i += 1) {
  const cube = cloudBlocks[i];
  tempObject.position.copy(cube.position);
  tempObject.rotation.set(0, 0, 0);
  tempObject.scale.copy(cube.scale);
  tempObject.updateMatrix();
  cloudBlockMesh.setMatrixAt(i, tempObject.matrix);
  cloudBlockMesh.setColorAt(i, cube.color);
}
cloudBlockMesh.instanceMatrix.needsUpdate = true;
cloudBlockMesh.instanceColor.needsUpdate = true;
scene.add(cloudBlockMesh);

// Glowing pollen, fireflies and moisture motes in world space.
const particleCount = 300;
const particlePositions = new Float32Array(particleCount * 3);
const particleSizes = new Float32Array(particleCount);
const particlePhases = new Float32Array(particleCount);
const particleColors = new Float32Array(particleCount * 3);
for (let i = 0; i < particleCount; i += 1) {
  let x;
  let y;
  let z;
  if (i < 110) {
    x = 32 + (random() - 0.5) * 13;
    y = 2 + random() * 8;
    z = 11 + (random() - 0.5) * 11;
  } else if (i < 200) {
    x = 18.2 + (random() - 0.5) * 10;
    y = 2 + random() * 10;
    z = -2 + (random() - 0.5) * 12;
  } else {
    x = lerp(-42, 56, random());
    y = 3 + random() * 29;
    z = lerp(-28, 36, random());
  }
  particlePositions[i * 3] = x;
  particlePositions[i * 3 + 1] = y;
  particlePositions[i * 3 + 2] = z;
  particleSizes[i] = 0.8 + Math.pow(random(), 2.7) * 3.8;
  particlePhases[i] = random() * TAU;
  const warm = random() > 0.23;
  const color = new THREE.Color(warm ? (random() > 0.4 ? "#ffd28a" : "#ffb460") : "#7effd8");
  particleColors[i * 3] = color.r;
  particleColors[i * 3 + 1] = color.g;
  particleColors[i * 3 + 2] = color.b;
}
const particleGeometry = new THREE.BufferGeometry();
particleGeometry.setAttribute("position", new THREE.BufferAttribute(particlePositions, 3));
particleGeometry.setAttribute("aSize", new THREE.BufferAttribute(particleSizes, 1));
particleGeometry.setAttribute("aPhase", new THREE.BufferAttribute(particlePhases, 1));
particleGeometry.setAttribute("aColor", new THREE.BufferAttribute(particleColors, 3));
const particleMaterial = new THREE.ShaderMaterial({
  transparent: true,
  depthWrite: false,
  blending: THREE.AdditiveBlending,
  uniforms: {
    uTime: { value: 0 },
    uPixelRatio: { value: 1 },
  },
  vertexShader: `
    attribute float aSize;
    attribute float aPhase;
    attribute vec3 aColor;
    varying vec3 vColor;
    varying float vTwinkle;
    uniform float uTime;
    uniform float uPixelRatio;
    void main() {
      vec3 p = position;
      p.y += sin(uTime * 0.45 + aPhase * 2.3) * 0.55;
      p.x += sin(uTime * 0.28 + aPhase) * 0.35;
      vec4 mvPosition = modelViewMatrix * vec4(p, 1.0);
      gl_Position = projectionMatrix * mvPosition;
      float perspective = 400.0 / max(20.0, -mvPosition.z);
      gl_PointSize = aSize * perspective * uPixelRatio;
      vColor = aColor;
      vTwinkle = 0.48 + 0.52 * (0.5 + 0.5 * sin(uTime * 1.8 + aPhase * 4.0));
    }
  `,
  fragmentShader: `
    precision highp float;
    varying vec3 vColor;
    varying float vTwinkle;
    void main() {
      float d = length(gl_PointCoord - 0.5);
      float core = smoothstep(0.5, 0.03, d);
      float glow = smoothstep(0.5, 0.16, d) * 0.44;
      float alpha = (core * 0.7 + glow * 0.65) * vTwinkle;
      gl_FragColor = vec4(vColor * (0.9 + core * 1.35), alpha);
    }
  `,
});
const particles = new THREE.Points(particleGeometry, particleMaterial);
particles.renderOrder = 6;
scene.add(particles);

// Post-processing -------------------------------------------------------------
const composer = new EffectComposer(renderer);
const renderPass = new RenderPass(scene, camera);
composer.addPass(renderPass);
const bloomPass = new UnrealBloomPass(new THREE.Vector2(WIDTH, HEIGHT), 0.26, 0.56, 1.24);
composer.addPass(bloomPass);

const GradeShader = {
  uniforms: {
    tDiffuse: { value: null },
    uTime: { value: 0 },
    uSunUv: { value: new THREE.Vector2(0.79, 0.72) },
    uResolution: { value: new THREE.Vector2(WIDTH, HEIGHT) },
    uRayStrength: { value: 0.075 },
    uTheme: { value: 0 },
    uLeftFade: { value: 0.78 },
  },
  vertexShader: `
    varying vec2 vUv;
    void main() {
      vUv = uv;
      gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
    }
  `,
  fragmentShader: `
    precision highp float;
    varying vec2 vUv;
    uniform sampler2D tDiffuse;
    uniform float uTime;
    uniform vec2 uSunUv;
    uniform vec2 uResolution;
    uniform float uRayStrength;
    uniform float uTheme;
    uniform float uLeftFade;

    float hash(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }

    void main() {
      vec2 uv = vUv;
      vec2 centered = uv - 0.5;
      float aberration = dot(centered, centered) * 0.0012;
      vec3 color;
      color.r = texture2D(tDiffuse, uv + centered * aberration).r;
      color.g = texture2D(tDiffuse, uv).g;
      color.b = texture2D(tDiffuse, uv - centered * aberration).b;

      float sourceLuma = dot(color, vec3(0.2126, 0.7152, 0.0722));
      float greenMask = smoothstep(0.012, 0.105, color.g - color.r)
                      * smoothstep(-0.015, 0.065, color.g - color.b);
      if (uTheme > 0.5 && uTheme < 1.5) {
        vec3 ice = vec3(sourceLuma * 0.68, sourceLuma * 0.94 + 0.025, sourceLuma * 1.10 + 0.048);
        color = mix(color, ice, greenMask * 0.88);
        float frostedLuma = dot(color, vec3(0.2126, 0.7152, 0.0722));
        color = mix(color, vec3(frostedLuma), 0.13);
        color *= vec3(0.82, 0.98, 1.16);
        color += vec3(0.005, 0.016, 0.029);
      } else if (uTheme > 1.5) {
        vec3 rust = vec3(sourceLuma * 1.68 + 0.025, sourceLuma * 0.84 + 0.012, sourceLuma * 0.40 + 0.004);
        float warmGreenMask = smoothstep(-0.04, 0.05, color.g - color.r)
                            * smoothstep(-0.10, 0.015, color.g - color.b);
        color = mix(color, rust, warmGreenMask * 0.94);
        color *= vec3(1.13, 0.94, 0.82);
        color += vec3(0.014, 0.004, -0.002);
      }

      vec2 toSun = uv - uSunUv;
      float radius = length(toSun);
      float angle = atan(toSun.y, toSun.x);
      float rayPattern = pow(0.5 + 0.5 * sin(angle * 19.0 + sin(angle * 7.0) * 2.1), 8.0);
      rayPattern += pow(0.5 + 0.5 * sin(angle * 31.0 - 1.8), 12.0) * 0.34;
      float rays = rayPattern * smoothstep(0.92, 0.08, radius) * smoothstep(0.01, 0.18, radius);
      vec3 rayTint = uTheme < 0.5
        ? vec3(1.0, 0.63, 0.32)
        : (uTheme < 1.5 ? vec3(0.46, 0.78, 1.0) : vec3(1.0, 0.47, 0.22));
      color += rayTint * rays * uRayStrength;

      float luma = dot(color, vec3(0.2126, 0.7152, 0.0722));
      color = mix(vec3(luma), color, 1.105);
      if (uTheme < 0.5) color *= vec3(1.035, 1.005, 0.965);
      color += vec3(-0.004, 0.008, 0.018) * (1.0 - smoothstep(0.0, 0.38, luma));
      color = max(color, 0.0);

      float leftMask = 1.0 - smoothstep(0.02, 0.47, uv.x);
      color *= mix(1.0, 0.46, leftMask * uLeftFade);
      color += vec3(-0.002, 0.012, 0.025) * leftMask * uLeftFade;

      vec2 vignetteUv = centered * vec2(1.06, 1.18);
      float vignette = smoothstep(0.84, 0.24, length(vignetteUv));
      color *= mix(0.56, 1.0, vignette);

      float grain = hash(uv * uResolution + fract(uTime) * 37.0) - 0.5;
      color += grain * 0.018;
      gl_FragColor = vec4(color, 1.0);
    }
  `,
};
const gradePass = new ShaderPass(GradeShader);
composer.addPass(gradePass);
composer.addPass(new OutputPass());

// Mode switching and render loop ---------------------------------------------
const FROST_CAMERA = {
  position: new THREE.Vector3(4, 39, 86),
  target: new THREE.Vector3(8, 25, -12),
  fov: 45,
};
const REDROCK_CAMERA = {
  position: new THREE.Vector3(-35, 41, 76),
  target: new THREE.Vector3(3.5, 19.5, -9),
  fov: 47,
};

const THEMES = {
  verdant: {
    id: 0,
    sky: {
      zenith: "#082b43",
      mid: "#2d7a8c",
      horizon: "#e9a86d",
      low: "#214c59",
      sun: "#ffd39a",
    },
    fog: { color: "#4f8587", density: 0.00315 },
    hemisphere: { sky: "#aedfff", ground: "#17362e", intensity: 0.68 },
    sun: { color: "#ffc98f", intensity: 2.55 },
    fill: { color: "#7fd5e2", intensity: 0.58 },
    bounce: { color: "#ff9c50", intensity: 32 },
    water: {
      deep: "#042d3c",
      mid: "#0a5b68",
      bright: "#43b2aa",
      sky: "#ca9b72",
      sun: "#ffd49d",
      fog: "#4f8587",
    },
    waterfall: { tint: "#d8fff7", deep: "#087d9b", foam: "#e9fff8" },
    portal: { cyan: "#25d8ca", gold: "#ffb65c", violet: "#3889ed" },
    cloud: { color: "#ffffff", emissive: "#ffbc88", emissiveIntensity: 0.23 },
    rayStrength: 0.055,
    bloom: 0.26,
    exposure: 1.02,
  },
  frost: {
    id: 1,
    sky: {
      zenith: "#020b24",
      mid: "#082d48",
      horizon: "#55a6b4",
      low: "#0a2237",
      sun: "#b5efff",
    },
    fog: { color: "#537b9b", density: 0.00355 },
    hemisphere: { sky: "#84bfff", ground: "#15233e", intensity: 0.94 },
    sun: { color: "#b8dcff", intensity: 2.18 },
    fill: { color: "#83d8ff", intensity: 0.96 },
    bounce: { color: "#78bfe4", intensity: 28 },
    water: {
      deep: "#031b35",
      mid: "#0c5573",
      bright: "#66cee0",
      sky: "#79bddb",
      sun: "#c2ecff",
      fog: "#537b9b",
    },
    waterfall: { tint: "#d2f7ff", deep: "#1b6f9f", foam: "#f5ffff" },
    portal: { cyan: "#6edfff", gold: "#ffd08f", violet: "#7e8fff" },
    cloud: { color: "#a6c8e5", emissive: "#69b7e7", emissiveIntensity: 0.26 },
    rayStrength: 0.032,
    bloom: 0.42,
    exposure: 0.94,
  },
  redrock: {
    id: 2,
    sky: {
      zenith: "#251831",
      mid: "#763b52",
      horizon: "#ff9a62",
      low: "#4d2931",
      sun: "#ffb35f",
    },
    fog: { color: "#99685c", density: 0.00375 },
    hemisphere: { sky: "#ffd5a5", ground: "#38211d", intensity: 0.82 },
    sun: { color: "#ff9d65", intensity: 2.68 },
    fill: { color: "#d6a37c", intensity: 0.82 },
    bounce: { color: "#ff8e45", intensity: 40 },
    water: {
      deep: "#102d36",
      mid: "#155968",
      bright: "#65b9ab",
      sky: "#ffae74",
      sun: "#ffd0a0",
      fog: "#99685c",
    },
    waterfall: { tint: "#ffe8ce", deep: "#a34d35", foam: "#fff4df" },
    portal: { cyan: "#4fe6dc", gold: "#ffc068", violet: "#ff7148" },
    cloud: { color: "#ffb88e", emissive: "#ff7548", emissiveIntensity: 0.34 },
    rayStrength: 0.092,
    bloom: 0.32,
    exposure: 0.99,
  },
};

const MODE_CONFIG = {
  hero: { camera: HERO_CAMERA, theme: "verdant", leftFade: 0.78 },
  card: { camera: CARD_CAMERA, theme: "verdant", leftFade: 0.12 },
  frost: { camera: FROST_CAMERA, theme: "frost", leftFade: 0.32 },
  "frost-card": { camera: CARD_CAMERA, theme: "frost", leftFade: 0.12 },
  redrock: { camera: REDROCK_CAMERA, theme: "redrock", leftFade: 0.34 },
  "redrock-card": { camera: CARD_CAMERA, theme: "redrock", leftFade: 0.12 },
};

let activeMode = "hero";
let elapsed = 0;
let animationRunning = true;
const clock = new THREE.Clock();

function projectSunToUv(cameraInstance) {
  const projected = cameraInstance.position.clone().add(sunDirection.clone().multiplyScalar(150)).project(cameraInstance);
  return new THREE.Vector2(projected.x * 0.5 + 0.5, projected.y * 0.5 + 0.5);
}

function applyTheme(themeName) {
  const theme = THEMES[themeName];
  const isFrost = theme.id === 1;
  const isRedrock = theme.id === 2;

  frostLayer.visible = isFrost;
  redrockLayer.visible = isRedrock;
  coolLeafMesh.visible = !isRedrock;
  warmLeafMesh.visible = !isFrost && !isRedrock;
  coolTrunkMesh.visible = true;
  warmTrunkMesh.visible = !isFrost;

  const skyUniforms = skyMaterial.uniforms;
  skyUniforms.uTheme.value = theme.id;
  skyUniforms.uZenith.value.set(theme.sky.zenith);
  skyUniforms.uMidSky.value.set(theme.sky.mid);
  skyUniforms.uHorizon.value.set(theme.sky.horizon);
  skyUniforms.uLowSky.value.set(theme.sky.low);
  skyUniforms.uSunColor.value.set(theme.sky.sun);

  scene.fog.color.set(theme.fog.color);
  scene.fog.density = theme.fog.density;
  hemisphere.color.set(theme.hemisphere.sky);
  hemisphere.groundColor.set(theme.hemisphere.ground);
  hemisphere.intensity = theme.hemisphere.intensity;
  sunLight.color.set(theme.sun.color);
  sunLight.intensity = theme.sun.intensity;
  coolFill.color.set(theme.fill.color);
  coolFill.intensity = theme.fill.intensity;
  warmBounce.color.set(theme.bounce.color);
  warmBounce.intensity = theme.bounce.intensity;

  for (const material of waterMaterials) {
    material.uniforms.uDeep.value.set(theme.water.deep);
    material.uniforms.uMid.value.set(theme.water.mid);
    material.uniforms.uBright.value.set(theme.water.bright);
    material.uniforms.uSky.value.set(theme.water.sky);
    material.uniforms.uSun.value.set(theme.water.sun);
    material.uniforms.uFog.value.set(theme.water.fog);
  }
  for (const material of waterfallMaterials) {
    material.uniforms.uTint.value.set(theme.waterfall.tint);
    material.uniforms.uDeep.value.set(theme.waterfall.deep);
    material.uniforms.uFoam.value.set(theme.waterfall.foam);
  }
  portalMaterial.uniforms.uCyan.value.set(theme.portal.cyan);
  portalMaterial.uniforms.uGold.value.set(theme.portal.gold);
  portalMaterial.uniforms.uViolet.value.set(theme.portal.violet);
  cloudBlockMat.color.set(theme.cloud.color);
  cloudBlockMat.emissive.set(theme.cloud.emissive);
  cloudBlockMat.emissiveIntensity = theme.cloud.emissiveIntensity;

  gradePass.uniforms.uTheme.value = theme.id;
  gradePass.uniforms.uRayStrength.value = theme.rayStrength;
  bloomPass.strength = theme.bloom;
  renderer.toneMappingExposure = theme.exposure;
}

function updateArtMode(mode) {
  const config = MODE_CONFIG[mode] ?? MODE_CONFIG.hero;
  activeMode = MODE_CONFIG[mode] ? mode : "hero";
  const preset = config.camera;
  camera.position.copy(preset.position);
  camera.fov = preset.fov;
  camera.lookAt(preset.target);
  camera.updateProjectionMatrix();
  camera.updateMatrixWorld();
  const sunUv = projectSunToUv(camera);
  gradePass.uniforms.uSunUv.value.copy(sunUv);
  gradePass.uniforms.uLeftFade.value = config.leftFade;
  applyTheme(config.theme);
}

window.setArtMode = (mode, pauseAnimation = false) => {
  if (pauseAnimation) animationRunning = false;
  updateArtMode(mode);
  renderFrame(elapsed);
};

function renderFrame(timeSeconds) {
  skyMaterial.uniforms.uTime.value = timeSeconds;
  portalMaterial.uniforms.uTime.value = timeSeconds;
  particleMaterial.uniforms.uTime.value = timeSeconds;
  gradePass.uniforms.uTime.value = timeSeconds;
  for (const material of waterMaterials) material.uniforms.uTime.value = timeSeconds;
  for (const material of waterfallMaterials) material.uniforms.uTime.value = timeSeconds;
  composer.render();
}

function animate() {
  if (!animationRunning) return;
  elapsed = 8.5 + clock.getElapsedTime();
  renderFrame(elapsed);
  requestAnimationFrame(animate);
}

updateArtMode("hero");
renderFrame(8.5);
requestAnimationFrame(() => {
  const loading = document.getElementById("loading");
  if (loading) {
    loading.style.opacity = "0";
    setTimeout(() => loading.remove(), 500);
  }
  window.__SCENE_READY__ = true;
  animate();
});

console.log(
  `Aetheris ready — leaves:${leafCubes.length}, trunks:${trunkCubes.length}, island blocks:${allFloatingBlocks.length}, particles:${particleCount}`,
);
