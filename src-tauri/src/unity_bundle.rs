use std::collections::HashMap;
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const CLASS_TEXTURE2D: i32 = 28;
#[allow(dead_code)]
pub const CLASS_TEXT_ASSET: i32 = 49;
#[allow(dead_code)]
pub const CLASS_AUDIO_CLIP: i32 = 83;
pub const CLASS_MONO_BEHAVIOUR: i32 = 114;
pub const CLASS_ASSET_BUNDLE: i32 = 142;
pub const CLASS_SPRITE: i32 = 213;

/// Unity 내장 CommonString 테이블 (offset & 0x8000_0000 일 때 사용)
fn common_string(offset: u32) -> &'static str {
    match offset {
        0 => "AABB",
        5 => "AnimationClip",
        19 => "AnimationCurve",
        34 => "AnimationState",
        49 => "Array",
        55 => "Base",
        60 => "BitField",
        69 => "bitset",
        76 => "bool",
        81 => "char",
        86 => "ColorRGBA",
        96 => "Component",
        106 => "data",
        111 => "deque",
        117 => "double",
        124 => "dynamic_array",
        138 => "FastPropertyName",
        155 => "first",
        161 => "float",
        167 => "Font",
        172 => "GameObject",
        183 => "Generic Mono",
        196 => "GradientNEW",
        208 => "GUID",
        213 => "GUIStyle",
        222 => "int",
        226 => "list",
        231 => "long long",
        241 => "map",
        245 => "Matrix4x4f",
        256 => "MdFour",
        263 => "MonoBehaviour",
        277 => "MonoScript",
        288 => "m_ByteSize",
        299 => "m_Curve",
        307 => "m_EditorClassIdentifier",
        331 => "m_EditorHideFlags",
        349 => "m_Enabled",
        359 => "m_ExtensionPtr",
        374 => "m_GameObject",
        387 => "m_Index",
        395 => "m_IsArray",
        405 => "m_IsStatic",
        416 => "m_MetaFlag",
        427 => "m_Name",
        434 => "m_ObjectHideFlags",
        452 => "m_PrefabInternal",
        469 => "m_PrefabParentObject",
        490 => "m_Script",
        499 => "m_StaticEditorFlags",
        519 => "m_Type",
        526 => "m_Version",
        536 => "Object",
        543 => "pair",
        548 => "PPtr<Component>",
        564 => "PPtr<GameObject>",
        581 => "PPtr<Material>",
        596 => "PPtr<MonoBehaviour>",
        616 => "PPtr<MonoScript>",
        633 => "PPtr<Object>",
        646 => "PPtr<Prefab>",
        659 => "PPtr<Sprite>",
        672 => "PPtr<TextAsset>",
        688 => "PPtr<Texture>",
        702 => "PPtr<Texture2D>",
        718 => "PPtr<Transform>",
        734 => "Prefab",
        741 => "Quaternionf",
        753 => "Rectf",
        759 => "RectInt",
        767 => "RectOffset",
        778 => "second",
        785 => "set",
        789 => "short",
        795 => "size",
        800 => "SInt16",
        807 => "SInt32",
        814 => "SInt64",
        821 => "SInt8",
        827 => "staticvector",
        840 => "string",
        847 => "TextAsset",
        857 => "TextMesh",
        866 => "Texture",
        874 => "Texture2D",
        884 => "Transform",
        894 => "TypelessData",
        907 => "UInt16",
        914 => "UInt32",
        921 => "UInt64",
        928 => "UInt8",
        934 => "unsigned int",
        947 => "unsigned long long",
        966 => "unsigned short",
        981 => "vector",
        988 => "Vector2f",
        997 => "Vector3f",
        1006 => "Vector4f",
        1015 => "m_ScriptingClassIdentifier",
        1042 => "Gradient",
        1051 => "Type*",
        1057 => "int2_storage",
        1070 => "int3_storage",
        1083 => "BoundsInt",
        1093 => "m_CorrespondingSourceObject",
        1121 => "m_PrefabInstance",
        1138 => "m_PrefabAsset",
        1152 => "FileSize",
        1161 => "Hash128",
        _ => "",
    }
}

struct BinReader<'a> {
    data: &'a [u8],
    pos: usize,
    big_endian: bool,
}

impl<'a> BinReader<'a> {
    fn new(data: &'a [u8], big_endian: bool) -> Self {
        Self {
            data,
            pos: 0,
            big_endian,
        }
    }

    fn align4(&mut self) {
        let rem = self.pos & 3;
        if rem != 0 {
            self.pos = (self.pos + (4 - rem)).min(self.data.len());
        }
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self
            .pos
            .checked_add(n)
            .is_none_or(|end| end > self.data.len())
        {
            return Err(format!(
                "바이너리 EOF: pos={} need={} len={}",
                self.pos,
                n,
                self.data.len()
            ));
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_i8(&mut self) -> Result<i8, String> {
        Ok(self.read_u8()? as i8)
    }

    fn read_u16(&mut self) -> Result<u16, String> {
        let b = self.read_bytes(2)?;
        Ok(if self.big_endian {
            u16::from_be_bytes([b[0], b[1]])
        } else {
            u16::from_le_bytes([b[0], b[1]])
        })
    }

    fn read_i16(&mut self) -> Result<i16, String> {
        Ok(self.read_u16()? as i16)
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let b = self.read_bytes(4)?;
        Ok(if self.big_endian {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        })
    }

    fn read_i32(&mut self) -> Result<i32, String> {
        Ok(self.read_u32()? as i32)
    }

    /// 개수 필드(i32)를 읽고, 음수이거나 남은 바이트로 담을 수 없는 값이면 오류를 돌려준다.
    /// (손상된 파일의 거대한 개수가 `Vec::with_capacity`에서 프로세스를 중단시키지 않도록)
    fn read_count_i32(&mut self, min_elem_size: usize, what: &str) -> Result<usize, String> {
        let raw = self.read_i32()?;
        if raw < 0 {
            return Err(format!("{what} 개수가 음수입니다: {raw}"));
        }
        self.check_count(raw as usize, min_elem_size, what)
    }

    /// 개수 필드(u32)를 읽고 남은 바이트 기준으로 검증한다.
    fn read_count_u32(&mut self, min_elem_size: usize, what: &str) -> Result<usize, String> {
        let raw = self.read_u32()? as usize;
        self.check_count(raw, min_elem_size, what)
    }

    fn check_count(&self, count: usize, min_elem_size: usize, what: &str) -> Result<usize, String> {
        let remaining = self.data.len().saturating_sub(self.pos);
        match count.checked_mul(min_elem_size.max(1)) {
            Some(need) if need <= remaining => Ok(count),
            _ => Err(format!(
                "{what} 개수가 남은 데이터보다 큽니다: {count} (남은 {remaining} 바이트)"
            )),
        }
    }

    fn read_u64(&mut self) -> Result<u64, String> {
        let b = self.read_bytes(8)?;
        Ok(if self.big_endian {
            u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
        } else {
            u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
        })
    }

    fn read_i64(&mut self) -> Result<i64, String> {
        Ok(self.read_u64()? as i64)
    }

    fn read_f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.read_u32()?))
    }

    fn read_f64(&mut self) -> Result<f64, String> {
        Ok(f64::from_bits(self.read_u64()?))
    }

    fn read_cstring(&mut self) -> Result<String, String> {
        let start = self.pos;
        while self.pos < self.data.len() && self.data[self.pos] != 0 {
            self.pos += 1;
        }
        let s = String::from_utf8_lossy(&self.data[start..self.pos]).to_string();
        if self.pos < self.data.len() {
            self.pos += 1;
        }
        Ok(s)
    }
}

fn decompress_block(
    compressed: &[u8],
    uncompressed_size: usize,
    comp_type: u32,
) -> Result<Vec<u8>, String> {
    match comp_type {
        0 => {
            if compressed.len() != uncompressed_size {
                return Err(format!(
                    "비압축 블록 크기 불일치: {} / {uncompressed_size}",
                    compressed.len()
                ));
            }
            Ok(compressed.to_vec())
        }
        1 => {
            if compressed.len() < 5 {
                return Err("LZMA 압축 데이터가 너무 짧습니다 (5바이트 헤더 필요).".into());
            }
            // UnityFS LZMA 블록은 5바이트 props 뒤에 바로 원시 스트림이 오고, .lzma 파일 헤더의
            // 8바이트 압축 해제 크기 필드가 없다. 크기는 블록 정보에서 받은 값을 넘겨준다.
            let mut out = Vec::new();
            out.try_reserve_exact(uncompressed_size).map_err(|e| {
                format!("LZMA 출력 버퍼 할당 실패 ({uncompressed_size} 바이트): {e}")
            })?;
            let mut cursor = Cursor::new(compressed);
            let options = lzma_rs::decompress::Options {
                unpacked_size: lzma_rs::decompress::UnpackedSize::UseProvided(Some(
                    uncompressed_size as u64,
                )),
                ..Default::default()
            };
            lzma_rs::lzma_decompress_with_options(&mut cursor, &mut out, &options)
                .map_err(|e| format!("LZMA 압축 해제 실패: {e}"))?;
            if out.len() != uncompressed_size {
                return Err(format!(
                    "LZMA 압축 해제 크기 불일치: {} / {uncompressed_size}",
                    out.len()
                ));
            }
            Ok(out)
        }
        // LZ4 최대 압축률(약 255:1)을 넘는 크기는 손상된 블록 정보로 보고 할당 전에 거부한다.
        2 | 3 if uncompressed_size > compressed.len().saturating_mul(255).saturating_add(64) => {
            Err(format!(
                "LZ4 블록 크기가 비정상입니다: {} → {uncompressed_size}",
                compressed.len()
            ))
        }
        2 | 3 => lz4_flex::block::decompress(compressed, uncompressed_size)
            .map_err(|e| format!("LZ4 압축 해제 실패: {e}")),
        other => Err(format!("지원하지 않는 UnityFS 압축 방식: {other}")),
    }
}

#[derive(Debug, Clone)]
pub struct BundleEntry {
    pub name: String,
    pub offset: u64,
    pub size: u64,
}

#[derive(Debug, Clone)]
struct BlockMeta {
    uncomp_offset: u64,
    uncomp_size: u32,
    comp_offset: u64,
    comp_size: u32,
    comp_type: u32,
}

impl BlockMeta {
    /// 압축하지 않은 블록의 `start`부터 `len`바이트를 파일에서 곧바로 `out` 뒤에 붙인다.
    /// DEFLATE 트랙 번들은 블록 하나가 파일 전체(938MB)라, 블록째 읽으면 메모리를 2.7GB까지 쓴다.
    fn append_raw(
        &self,
        f: &mut File,
        start: u64,
        len: u64,
        out: &mut Vec<u8>,
    ) -> Result<(), String> {
        if self.comp_size != self.uncomp_size {
            return Err(format!(
                "비압축 블록 크기 불일치: {} / {}",
                self.comp_size, self.uncomp_size
            ));
        }
        f.seek(SeekFrom::Start(self.comp_offset.saturating_add(start)))
            .map_err(|e| format!("블록 시크 실패: {e}"))?;
        let read = f
            .take(len)
            .read_to_end(out)
            .map_err(|e| format!("블록 읽기 실패: {e}"))?;
        if read as u64 != len {
            return Err(format!("블록이 잘렸습니다: {read} / {len}"));
        }
        Ok(())
    }
}

/// 대용량 UnityFS(1GB+) 스트리밍 지원 번들 핸들.
/// `open_assets_only`로 SerializedFile 영역만 메모리에 올리고,
/// `.resS`/`.resource` 스트리밍 데이터는 필요한 LZ4 블록만 온디맨드로 디코드한다.
pub struct UnityBundle {
    file_path: PathBuf,
    blocks: Vec<BlockMeta>,
    pub data: Vec<u8>,
    pub entries: Vec<BundleEntry>,
}

const MAX_HEADER_CSTRING_LEN: usize = 4096;
const MAX_COMP_INFO_SIZE: usize = 64 * 1024 * 1024;
const MAX_UNCOMP_INFO_SIZE: usize = 256 * 1024 * 1024;
const MAX_TYPE_TREE_DEPTH: usize = 64;

fn read_cstring_from_file(f: &mut File) -> Result<String, String> {
    let mut bytes = Vec::new();
    let mut buf = [0u8; 1];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("헤더 문자열 읽기 실패: {e}"))?;
        if n == 0 || buf[0] == 0 {
            break;
        }
        if bytes.len() >= MAX_HEADER_CSTRING_LEN {
            return Err("헤더 문자열이 비정상적으로 깁니다.".into());
        }
        bytes.push(buf[0]);
    }
    Ok(String::from_utf8_lossy(&bytes).to_string())
}

fn read_be_u32(f: &mut File) -> Result<u32, String> {
    let mut b = [0u8; 4];
    f.read_exact(&mut b)
        .map_err(|e| format!("u32 읽기 실패: {e}"))?;
    Ok(u32::from_be_bytes(b))
}

fn read_be_i64(f: &mut File) -> Result<i64, String> {
    let mut b = [0u8; 8];
    f.read_exact(&mut b)
        .map_err(|e| format!("i64 읽기 실패: {e}"))?;
    Ok(i64::from_be_bytes(b))
}

impl UnityBundle {
    /// 헤더와 블록 테이블만 읽고, SerializedFile(메타데이터)에 해당하는 앞쪽 블록만 압축 해제한다.
    pub fn open_assets_only(path: &Path) -> Result<Self, String> {
        let mut f = File::open(path)
            .map_err(|e| format!("번들 열기 실패 ({}): {e}", path.display()))?;
        let file_len = f
            .metadata()
            .map_err(|e| format!("번들 메타데이터 읽기 실패: {e}"))?
            .len();

        let sig = read_cstring_from_file(&mut f)?;
        if sig != "UnityFS" {
            return Err(format!("UnityFS 시그니처가 아닙니다: {sig}"));
        }
        let format_ver = read_be_u32(&mut f)?;
        let _unity_ver = read_cstring_from_file(&mut f)?;
        let _unity_rev = read_cstring_from_file(&mut f)?;
        let _bundle_size = read_be_i64(&mut f)?;
        let comp_info_size = read_be_u32(&mut f)? as usize;
        let uncomp_info_size = read_be_u32(&mut f)? as usize;
        let flags = read_be_u32(&mut f)?;

        let mut header_end = f
            .stream_position()
            .map_err(|e| format!("스트림 위치 확인 실패: {e}"))?;
        if format_ver >= 7 {
            let rem = header_end & 15;
            if rem != 0 {
                header_end += 16 - rem;
            }
        }

        let comp_type = flags & 0x3F;
        let info_at_end = (flags & 0x80) != 0;

        let (info_pos, mut blocks_start) = if info_at_end {
            let c_len = comp_info_size as u64;
            if file_len < c_len || file_len - c_len < header_end {
                return Err("번들 블록 정보 영역이 잘렸습니다.".into());
            }
            (file_len - c_len, header_end)
        } else {
            let end = header_end
                .checked_add(comp_info_size as u64)
                .ok_or("번들 헤더 블록 정보 오프셋 오버플로")?;
            if end > file_len {
                return Err("번들 헤더 블록 정보가 잘렸습니다.".into());
            }
            (header_end, end)
        };

        if comp_info_size > MAX_COMP_INFO_SIZE {
            return Err(format!(
                "번들 블록 정보 크기가 비정상적으로 큽니다: {comp_info_size}"
            ));
        }
        if uncomp_info_size > MAX_UNCOMP_INFO_SIZE {
            return Err(format!(
                "번들 압축 해제 블록 정보 크기가 비정상적으로 큽니다: {uncomp_info_size}"
            ));
        }

        if (flags & 0x200) != 0 {
            let rem = blocks_start & 15;
            if rem != 0 {
                blocks_start = blocks_start
                    .checked_add(16 - rem)
                    .ok_or("번들 블록 시작 오프셋 오버플로")?;
            }
        }

        f.seek(SeekFrom::Start(info_pos))
            .map_err(|e| format!("블록 정보 시크 실패: {e}"))?;
        let mut info_comp = Vec::new();
        info_comp
            .try_reserve_exact(comp_info_size)
            .map_err(|e| format!("블록 정보 버퍼 할당 실패 ({comp_info_size} 바이트): {e}"))?;
        info_comp.resize(comp_info_size, 0);
        f.read_exact(&mut info_comp)
            .map_err(|e| format!("블록 정보 읽기 실패: {e}"))?;

        let info_bytes = decompress_block(&info_comp, uncomp_info_size, comp_type)?;
        let mut ir = BinReader::new(&info_bytes, true);
        let _hash = ir.read_bytes(16)?;
        let block_count = ir.read_count_u32(10, "블록")?;

        let mut blocks = Vec::with_capacity(block_count);
        let mut cur_uncomp = 0u64;
        let mut cur_comp = blocks_start;
        for _ in 0..block_count {
            let u_sz = ir.read_u32()?;
            let c_sz = ir.read_u32()?;
            let b_flags = ir.read_u16()?;
            blocks.push(BlockMeta {
                uncomp_offset: cur_uncomp,
                uncomp_size: u_sz,
                comp_offset: cur_comp,
                comp_size: c_sz,
                comp_type: (b_flags & 0x3F) as u32,
            });
            cur_uncomp = cur_uncomp
                .checked_add(u_sz as u64)
                .ok_or("블록 압축 해제 오프셋 오버플로")?;
            cur_comp = cur_comp
                .checked_add(c_sz as u64)
                .ok_or("블록 압축 오프셋 오버플로")?;
            if cur_comp > file_len {
                return Err(format!(
                    "블록 정보가 파일 크기를 넘습니다: {cur_comp} > {file_len}"
                ));
            }
        }

        let dir_count = ir.read_count_u32(21, "디렉터리 엔트리")?;
        let mut entries = Vec::with_capacity(dir_count);
        for _ in 0..dir_count {
            let offset = ir.read_u64()?;
            let size = ir.read_u64()?;
            let _e_flags = ir.read_u32()?;
            let name = ir.read_cstring()?;
            entries.push(BundleEntry { name, offset, size });
        }

        // SerializedFile(main_assets_entry) 끝까지만 압축 해제해 메모리에 로드
        let needed_end: u64 = entries
            .iter()
            .find(|e| {
                let l = e.name.to_ascii_lowercase();
                !l.ends_with(".ress") && !l.ends_with(".resource")
            })
            .and_then(|e| e.offset.checked_add(e.size))
            .unwrap_or(cur_uncomp);

        // 블록 정보의 크기는 손상될 수 있으므로 할당 실패를 오류로 돌려준다 (중단 대신).
        let mut data = Vec::new();
        let want = usize::try_from(needed_end.min(cur_uncomp)).unwrap_or(usize::MAX);
        data.try_reserve(want)
            .map_err(|e| format!("번들 데이터 버퍼 할당 실패 ({want} 바이트): {e}"))?;
        let mut comp_buf = Vec::new();
        for blk in &blocks {
            if (data.len() as u64) >= needed_end {
                break;
            }
            if blk.comp_type == 0 {
                let len = (blk.uncomp_size as u64).min(needed_end - data.len() as u64);
                blk.append_raw(&mut f, 0, len, &mut data)?;
                continue;
            }
            let c_len = blk.comp_size as usize;
            if c_len > comp_buf.capacity() {
                comp_buf
                    .try_reserve(c_len.saturating_sub(comp_buf.len()))
                    .map_err(|e| format!("블록 읽기 버퍼 할당 실패 ({c_len} 바이트): {e}"))?;
            }
            f.seek(SeekFrom::Start(blk.comp_offset))
                .map_err(|e| format!("블록 시크 실패: {e}"))?;
            comp_buf.resize(c_len, 0);
            f.read_exact(&mut comp_buf)
                .map_err(|e| format!("블록 읽기 실패: {e}"))?;
            let decomp = decompress_block(&comp_buf, blk.uncomp_size as usize, blk.comp_type)?;
            data.extend_from_slice(&decomp);
        }

        Ok(Self {
            file_path: path.to_path_buf(),
            blocks,
            data,
            entries,
        })
    }

    #[allow(dead_code)]
    pub fn entry_bytes(&self, entry: &BundleEntry) -> Option<&[u8]> {
        let start = usize::try_from(entry.offset).ok()?;
        let size = usize::try_from(entry.size).ok()?;
        let end = start.checked_add(size)?;
        if end <= self.data.len() {
            Some(&self.data[start..end])
        } else {
            None
        }
    }

    /// `.resS` / `.resource`가 아닌 첫 SerializedFile 엔트리 반환
    pub fn main_assets_entry(&self) -> Option<&BundleEntry> {
        self.entries.iter().find(|e| {
            let lower = e.name.to_ascii_lowercase();
            !lower.ends_with(".ress") && !lower.ends_with(".resource")
        })
    }

    /// 압축 해제된 가상 오프셋 범위 `[offset, offset + size)`를 필요한 블록만 온디맨드로 디코드해 반환한다.
    pub fn read_uncompressed_range(&self, offset: u64, size: u64) -> Result<Vec<u8>, String> {
        if size == 0 {
            return Ok(Vec::new());
        }
        let end = offset
            .checked_add(size)
            .ok_or("스트리밍 오프셋 오버플로")?;

        // 이미 메모리에 올라온 구간이면 즉시 복사
        if end <= self.data.len() as u64 {
            let s = usize::try_from(offset).map_err(|_| "스트리밍 오프셋 오버플로")?;
            let e = usize::try_from(end).map_err(|_| "스트리밍 오프셋 오버플로")?;
            return Ok(self.data[s..e].to_vec());
        }

        // 이진 탐색으로 시작 블록 찾기
        let start_idx = self
            .blocks
            .partition_point(|b| b.uncomp_offset.saturating_add(b.uncomp_size as u64) <= offset);

        let mut f = File::open(&self.file_path)
            .map_err(|e| format!("번들 스트리밍 열기 실패: {e}"))?;
        let mut out = Vec::new();
        let want = usize::try_from(size).unwrap_or(usize::MAX);
        out.try_reserve(want)
            .map_err(|e| format!("스트리밍 버퍼 할당 실패 ({want} 바이트): {e}"))?;
        let mut comp_buf = Vec::new();

        for blk in &self.blocks[start_idx..] {
            if blk.uncomp_offset >= end {
                break;
            }
            let blk_end = blk.uncomp_offset.saturating_add(blk.uncomp_size as u64);
            if blk_end <= offset {
                continue;
            }
            if blk.comp_type == 0 {
                let start = offset.saturating_sub(blk.uncomp_offset);
                let len = end.min(blk_end) - blk.uncomp_offset - start;
                blk.append_raw(&mut f, start, len, &mut out)?;
                continue;
            }

            let c_len = blk.comp_size as usize;
            if c_len > comp_buf.capacity() {
                comp_buf
                    .try_reserve(c_len.saturating_sub(comp_buf.len()))
                    .map_err(|e| format!("스트리밍 블록 버퍼 할당 실패 ({c_len} 바이트): {e}"))?;
            }
            f.seek(SeekFrom::Start(blk.comp_offset))
                .map_err(|e| format!("스트리밍 블록 시크 실패: {e}"))?;
            comp_buf.resize(c_len, 0);
            f.read_exact(&mut comp_buf)
                .map_err(|e| format!("스트리밍 블록 읽기 실패: {e}"))?;
            let decomp = decompress_block(&comp_buf, blk.uncomp_size as usize, blk.comp_type)?;

            let slice_start = offset.saturating_sub(blk.uncomp_offset) as usize;
            let slice_end = end.min(blk_end).saturating_sub(blk.uncomp_offset) as usize;
            if slice_start < slice_end && slice_end <= decomp.len() {
                out.extend_from_slice(&decomp[slice_start..slice_end]);
            }
        }

        if out.len() as u64 != size {
            return Err(format!(
                "스트리밍 읽기 크기 불일치: expected={}, actual={}",
                size,
                out.len()
            ));
        }
        Ok(out)
    }

    /// 스트리밍 리소스(`.resS` / `.resource`)에서 특정 범위 바이트를 온디맨드로 읽어 반환한다.
    pub fn read_resource_bytes(&self, source_path: &str, offset: u64, size: u64) -> Option<Vec<u8>> {
        if size == 0 {
            return None;
        }
        let entry = find_resource_entry(&self.entries, source_path)?;

        if offset.checked_add(size)? > entry.size {
            return None;
        }
        let abs_offset = entry.offset.checked_add(offset)?;
        self.read_uncompressed_range(abs_offset, size).ok()
    }
}

fn find_resource_entry<'a>(entries: &'a [BundleEntry], source_path: &str) -> Option<&'a BundleEntry> {
    let file_name = source_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(source_path);
    let file_name_lower = file_name.to_ascii_lowercase();

    if !file_name_lower.is_empty() {
        let suffix_slash = format!("/{file_name_lower}");
        let suffix_backslash = format!("\\{file_name_lower}");
        if let Some(found) = entries
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(file_name))
            .or_else(|| {
                entries.iter().find(|e| {
                    let l = e.name.to_ascii_lowercase();
                    l.ends_with(&suffix_slash) || l.ends_with(&suffix_backslash)
                })
            })
        {
            return Some(found);
        }
    }

    // 이름 매칭 실패 시에는 같은 확장자(.resS 또는 .resource)만 폴백한다.
    let want_ext = if file_name_lower.ends_with(".ress") {
        Some(".ress")
    } else if file_name_lower.ends_with(".resource") {
        Some(".resource")
    } else {
        None
    };

    match want_ext {
        Some(ext) => entries
            .iter()
            .find(|e| e.name.to_ascii_lowercase().ends_with(ext)),
        None => entries.iter().find(|e| {
            let l = e.name.to_ascii_lowercase();
            l.ends_with(".ress") || l.ends_with(".resource")
        }),
    }
}

#[derive(Debug, Clone)]
pub struct TypeTreeNode {
    pub level: u8,
    pub type_name: String,
    pub field_name: String,
    pub meta_flag: u32,
}

#[derive(Debug, Clone)]
pub struct SerializedType {
    pub class_id: i32,
    pub nodes: Vec<TypeTreeNode>,
}

#[derive(Debug, Clone)]
pub struct ObjectInfo {
    #[allow(dead_code)]
    pub path_id: i64,
    pub byte_start: usize,
    pub byte_size: usize,
    pub type_id: usize,
    pub class_id: i32,
}

#[derive(Debug, Clone)]
pub enum AssetValue {
    #[allow(dead_code)]
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    String(String),
    Bytes(Vec<u8>),
    Array(Vec<AssetValue>),
    Object(HashMap<String, AssetValue>),
}

impl AssetValue {
    pub fn get(&self, key: &str) -> Option<&AssetValue> {
        match self {
            AssetValue::Object(map) => map.get(key),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            AssetValue::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            AssetValue::Int(v) => Some(*v),
            AssetValue::UInt(v) => Some(*v as i64),
            AssetValue::Float(v) => Some(*v as i64),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            AssetValue::UInt(v) => Some(*v),
            AssetValue::Int(v) if *v >= 0 => Some(*v as u64),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            AssetValue::Float(v) => Some(*v),
            AssetValue::Int(v) => Some(*v as f64),
            AssetValue::UInt(v) => Some(*v as f64),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            AssetValue::Bytes(b) => Some(b.as_slice()),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[AssetValue]> {
        match self {
            AssetValue::Array(a) => Some(a.as_slice()),
            _ => None,
        }
    }
}

/// 소유형 SerializedFile 인덱스 (세션 캐시에서 스레드 안전 공유 가능)
pub struct SerializedFileIndex {
    big_endian: bool,
    pub types: Vec<SerializedType>,
    pub objects: Vec<ObjectInfo>,
    path_id_map: HashMap<i64, usize>,
}

fn resolve_tt_str(buf: &[u8], offset: u32) -> String {
    if (offset & 0x8000_0000) != 0 {
        return common_string(offset & 0x7FFF_FFFF).to_string();
    }
    let idx = offset as usize;
    if idx >= buf.len() {
        return String::new();
    }
    let end = buf[idx..]
        .iter()
        .position(|&b| b == 0)
        .map(|p| idx + p)
        .unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[idx..end]).to_string()
}

impl SerializedFileIndex {
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        let mut r = BinReader::new(data, true);
        let _meta_size = r.read_u32()?;
        let _file_size = r.read_u32()? as u64;
        let version = r.read_u32()?;
        let mut data_offset = r.read_u32()? as usize;
        let big_endian = r.read_u8()? != 0;
        let _reserved = r.read_bytes(3)?;

        if version >= 22 {
            let _meta_size_64 = r.read_u32()?;
            let _file_size_64 = r.read_u64()?;
            data_offset = usize::try_from(r.read_u64()?)
                .map_err(|_| "SerializedFile data_offset 오버플로")?;
            let _unk = r.read_i64()?;
        }

        r.big_endian = big_endian;
        let _unity_version = r.read_cstring()?;
        let _target_platform = r.read_i32()?;
        let enable_type_tree = r.read_u8()? != 0;

        let type_count = r.read_count_i32(20, "SerializedType")?;
        let mut types = Vec::with_capacity(type_count);
        for _ in 0..type_count {
            let class_id = r.read_i32()?;
            let _is_stripped = if version >= 16 { r.read_u8()? } else { 0 };
            let script_type_index = if version >= 17 { r.read_i16()? } else { -1 };
            if class_id == CLASS_MONO_BEHAVIOUR || script_type_index >= 0 {
                let _script_id = r.read_bytes(16)?;
            }
            let _old_type_hash = r.read_bytes(16)?;

            let mut nodes = Vec::new();
            if enable_type_tree {
                let node_count = r.read_count_i32(24, "TypeTree 노드")?;
                let str_buf_size = r.read_count_i32(1, "TypeTree 문자열 버퍼")?;
                let mut raw_nodes = Vec::with_capacity(node_count);
                for _ in 0..node_count {
                    let _ver = r.read_u16()?;
                    let level = r.read_u8()?;
                    let _type_flags = r.read_u8()?;
                    let type_str_off = r.read_u32()?;
                    let name_str_off = r.read_u32()?;
                    let _byte_size = r.read_i32()?;
                    let _index = r.read_i32()?;
                    let meta_flag = r.read_u32()?;
                    if version >= 19 {
                        let _ref_type_hash = r.read_u64()?;
                    }
                    raw_nodes.push((level, type_str_off, name_str_off, meta_flag));
                }
                let str_buf = r.read_bytes(str_buf_size)?;
                for (level, t_off, n_off, meta_flag) in raw_nodes {
                    nodes.push(TypeTreeNode {
                        level,
                        type_name: resolve_tt_str(str_buf, t_off),
                        field_name: resolve_tt_str(str_buf, n_off),
                        meta_flag,
                    });
                }
                if version >= 21 {
                    let dep_count = r.read_count_i32(4, "타입 의존성")?;
                    let _deps = r.read_bytes(dep_count * 4)?;
                }
            }
            types.push(SerializedType { class_id, nodes });
        }

        let obj_count = r.read_count_i32(20, "오브젝트")?;
        let mut objects = Vec::with_capacity(obj_count);
        let mut path_id_map = HashMap::with_capacity(obj_count);
        for idx in 0..obj_count {
            r.align4();
            let path_id = r.read_i64()?;
            let byte_start = if version >= 22 {
                usize::try_from(r.read_u64()?)
                    .map_err(|_| "오브젝트 byte_start 오버플로")?
            } else {
                r.read_u32()? as usize
            };
            let byte_size = r.read_u32()? as usize;
            let raw_type_id = r.read_i32()?;
            let type_id = usize::try_from(raw_type_id).unwrap_or(usize::MAX);
            let class_id = types.get(type_id).map(|t| t.class_id).unwrap_or(0);
            let abs_byte_start = data_offset
                .checked_add(byte_start)
                .ok_or("오브젝트 시작 오프셋 오버플로")?;
            objects.push(ObjectInfo {
                path_id,
                byte_start: abs_byte_start,
                byte_size,
                type_id,
                class_id,
            });
            path_id_map.insert(path_id, idx);
        }

        Ok(Self {
            big_endian,
            types,
            objects,
            path_id_map,
        })
    }

    pub fn objects_of_class(&self, class_id: i32) -> impl Iterator<Item = &ObjectInfo> {
        self.objects.iter().filter(move |o| o.class_id == class_id)
    }

    pub fn get_object(&self, path_id: i64) -> Option<&ObjectInfo> {
        self.path_id_map.get(&path_id).and_then(|&i| self.objects.get(i))
    }

    pub fn read_object(&self, data: &[u8], obj: &ObjectInfo) -> Result<AssetValue, String> {
        let stype = self
            .types
            .get(obj.type_id)
            .ok_or_else(|| format!("잘못된 type_id: {}", obj.type_id))?;
        if stype.nodes.is_empty() {
            return Err(format!("TypeTree가 비어 있습니다 (class_id={})", obj.class_id));
        }
        let end = obj
            .byte_start
            .checked_add(obj.byte_size)
            .ok_or("오브젝트 오프셋 오버플로")?;
        if end > data.len() {
            return Err("오브젝트 데이터 범위 초과".into());
        }
        let slice = &data[obj.byte_start..end];
        let mut r = BinReader::new(slice, self.big_endian);
        let (val, _) = read_node(&mut r, &stype.nodes, 0, 0)?;
        Ok(val)
    }
}

fn subtree_end(nodes: &[TypeTreeNode], start: usize) -> usize {
    let base_level = nodes[start].level;
    let mut i = start + 1;
    while i < nodes.len() && nodes[i].level > base_level {
        i += 1;
    }
    i
}

fn read_node(
    r: &mut BinReader<'_>,
    nodes: &[TypeTreeNode],
    idx: usize,
    depth: usize,
) -> Result<(AssetValue, usize), String> {
    if depth > MAX_TYPE_TREE_DEPTH {
        return Err(format!("TypeTree 깊이가 상한({MAX_TYPE_TREE_DEPTH})을 초과했습니다."));
    }
    let node = &nodes[idx];
    let end = subtree_end(nodes, idx);
    let align = (node.meta_flag & 0x4000) != 0;

    let val = match node.type_name.as_str() {
        "SInt8" => AssetValue::Int(r.read_i8()? as i64),
        "UInt8" | "char" => AssetValue::UInt(r.read_u8()? as u64),
        "SInt16" | "short" => AssetValue::Int(r.read_i16()? as i64),
        "UInt16" | "unsigned short" => AssetValue::UInt(r.read_u16()? as u64),
        "SInt32" | "int" => AssetValue::Int(r.read_i32()? as i64),
        "UInt32" | "unsigned int" | "Type*" => AssetValue::UInt(r.read_u32()? as u64),
        "SInt64" | "long long" => AssetValue::Int(r.read_i64()?),
        "UInt64" | "unsigned long long" | "FileSize" => AssetValue::UInt(r.read_u64()?),
        "float" => AssetValue::Float(r.read_f32()? as f64),
        "double" => AssetValue::Float(r.read_f64()?),
        "bool" => AssetValue::Bool(r.read_u8()? != 0),
        "string" => {
            let len = r.read_count_i32(1, "string")?;
            let bytes = r.read_bytes(len)?;
            let s = String::from_utf8_lossy(bytes).to_string();
            r.align4();
            AssetValue::String(s)
        }
        "TypelessData" => {
            let len = r.read_count_i32(1, "TypelessData")?;
            let bytes = r.read_bytes(len)?.to_vec();
            AssetValue::Bytes(bytes)
        }
        "Array" => {
            let len = r.read_count_i32(1, "Array")?;
            let elem_idx = idx + 2;
            if elem_idx < end {
                let elem_type = nodes[elem_idx].type_name.as_str();
                if matches!(elem_type, "UInt8" | "SInt8" | "char") {
                    let bytes = r.read_bytes(len)?.to_vec();
                    if align {
                        r.align4();
                    }
                    return Ok((AssetValue::Bytes(bytes), end));
                }
                let mut items = Vec::new();
                items
                    .try_reserve(len.min(65536))
                    .map_err(|e| format!("배열 버퍼 할당 실패: {e}"))?;
                for i in 0..len {
                    let before = r.pos;
                    let (v, _) = read_node(r, nodes, elem_idx, depth + 1)?;
                    if i == 0 && r.pos == before && len > 65536 {
                        return Err("0바이트 원소로 이루어진 거대한 배열을 거부했습니다.".into());
                    }
                    items.push(v);
                }
                AssetValue::Array(items)
            } else {
                AssetValue::Array(Vec::new())
            }
        }
        _ => {
            let mut map = HashMap::new();
            let mut c = idx + 1;
            while c < end {
                let child_name = nodes[c].field_name.clone();
                let (cv, next_c) = read_node(r, nodes, c, depth + 1)?;
                map.insert(child_name, cv);
                c = next_c;
            }
            AssetValue::Object(map)
        }
    };

    if align {
        r.align4();
    }
    Ok((val, end))
}

#[cfg(test)]
mod lzma_block_tests {
    use super::*;

    /// lzma-rs로 압축한 .lzma(13바이트 헤더)에서 8바이트 크기 필드를 빼 UnityFS 블록 배치(5바이트 props + 원시 스트림)를 만든다.
    fn unity_lzma_block(plain: &[u8]) -> Vec<u8> {
        let mut lzma = Vec::new();
        let options = lzma_rs::compress::Options {
            unpacked_size: lzma_rs::compress::UnpackedSize::WriteToHeader(Some(plain.len() as u64)),
        };
        lzma_rs::lzma_compress_with_options(&mut Cursor::new(plain), &mut lzma, &options).unwrap();
        let mut block = lzma[..5].to_vec();
        block.extend_from_slice(&lzma[13..]);
        block
    }

    #[test]
    fn unityfs_lzma_block_without_size_header_round_trips() {
        let plain: Vec<u8> = (0..50_000u32)
            .flat_map(|i| ((i * 7919) % 251).to_le_bytes())
            .collect();
        let block = unity_lzma_block(&plain);
        let out = decompress_block(&block, plain.len(), 1).expect("UnityFS LZMA 블록 해제");
        assert_eq!(out, plain);
    }

    #[test]
    fn corrupt_sizes_return_errors_instead_of_aborting() {
        assert!(decompress_block(&[0u8; 4], 1024 * 1024, 1).is_err());
        assert!(decompress_block(&[0u8; 16], usize::MAX / 2, 2).is_err());
        let mut r = BinReader::new(&[0xFF, 0xFF, 0xFF, 0xFF, 0, 0], false);
        assert!(r.read_count_i32(4, "test").is_err());
        let mut r = BinReader::new(&[0x10, 0x00, 0x00, 0x00, 0, 0, 0, 0], false);
        assert!(r.read_count_i32(4, "test").is_err());
        let mut r = BinReader::new(&[0x01, 0x00, 0x00, 0x00, 0, 0, 0, 0], false);
        assert_eq!(r.read_count_i32(4, "test"), Ok(1));
        let mut r = BinReader::new(&[1, 2, 3], false);
        assert!(r.read_bytes(usize::MAX).is_err());
        assert!(decompress_block(&[1, 2, 3], 4, 0).is_err());
    }

    #[test]
    fn read_node_rejects_negative_and_oversized_lengths() {
        let string_nodes = [TypeTreeNode {
            level: 0,
            type_name: "string".into(),
            field_name: "s".into(),
            meta_flag: 0,
        }];
        let neg_bytes = (-1i32).to_le_bytes();
        let mut r = BinReader::new(&neg_bytes, false);
        assert!(read_node(&mut r, &string_nodes, 0, 0).is_err());

        let array_nodes = [
            TypeTreeNode {
                level: 0,
                type_name: "Array".into(),
                field_name: "Array".into(),
                meta_flag: 0,
            },
            TypeTreeNode {
                level: 1,
                type_name: "int".into(),
                field_name: "size".into(),
                meta_flag: 0,
            },
            TypeTreeNode {
                level: 1,
                type_name: "Base".into(),
                field_name: "data".into(),
                meta_flag: 0,
            },
        ];
        let max_bytes = i32::MAX.to_le_bytes();
        let mut r = BinReader::new(&max_bytes, false);
        assert!(read_node(&mut r, &array_nodes, 0, 0).is_err());

        let mut huge_zero_elem = Vec::with_capacity(70_000);
        huge_zero_elem.extend_from_slice(&(65_537i32).to_le_bytes());
        huge_zero_elem.resize(70_000, 0);
        let mut r = BinReader::new(&huge_zero_elem, false);
        assert!(read_node(&mut r, &array_nodes, 0, 0).is_err());

        let deep_nodes: Vec<TypeTreeNode> = (0..=(MAX_TYPE_TREE_DEPTH + 2))
            .map(|lvl| TypeTreeNode {
                level: lvl as u8,
                type_name: "Obj".into(),
                field_name: format!("f{lvl}"),
                meta_flag: 0,
            })
            .collect();
        let mut r = BinReader::new(&[], false);
        assert!(read_node(&mut r, &deep_nodes, 0, 0).is_err());
    }

    #[test]
    fn find_resource_entry_avoids_empty_name_and_cross_extension_fallback() {
        let entries = vec![
            BundleEntry {
                name: "CAB-1".into(),
                offset: 0,
                size: 10,
            },
            BundleEntry {
                name: "CAB-1.resource".into(),
                offset: 10,
                size: 20,
            },
        ];
        assert_eq!(find_resource_entry(&entries, "foo.resS").map(|e| e.name.as_str()), None);
        assert_eq!(
            find_resource_entry(&entries, "other.resource").map(|e| e.name.as_str()),
            Some("CAB-1.resource")
        );
        assert_eq!(
            find_resource_entry(&entries, "").map(|e| e.name.as_str()),
            Some("CAB-1.resource")
        );
    }

    #[test]
    fn open_assets_only_rejects_oversized_uncomp_info_size() {
        let path = std::env::temp_dir().join(format!(
            "deflate_bms_rs_oversized_info_{}.bundle",
            std::process::id()
        ));
        let mut raw = Vec::new();
        raw.extend_from_slice(b"UnityFS\0");
        raw.extend_from_slice(&7u32.to_be_bytes());
        raw.extend_from_slice(b"5.x.x\0");
        raw.extend_from_slice(b"2022.3.62f2\0");
        raw.extend_from_slice(&64i64.to_be_bytes());
        raw.extend_from_slice(&5u32.to_be_bytes()); // comp_info_size
        raw.extend_from_slice(&u32::MAX.to_be_bytes()); // uncomp_info_size
        raw.extend_from_slice(&1u32.to_be_bytes()); // flags: LZMA
        raw.resize(raw.len() + 32, 0);
        std::fs::write(&path, &raw).unwrap();
        let res = UnityBundle::open_assets_only(&path);
        let _ = std::fs::remove_file(&path);
        assert!(res.is_err());
    }
}

#[cfg(test)]
mod raw_block_tests {
    use super::*;

    /// 압축하지 않은 블록 두 개로 된 작은 UnityFS 파일. 앞은 SerializedFile, 뒤는 `.resource`.
    fn write_bundle(name: &str, assets: &[u8], resource: &[u8], split: usize) -> PathBuf {
        let body = [assets, resource].concat();
        let mut info = vec![0u8; 16];
        info.extend_from_slice(&2u32.to_be_bytes());
        for size in [split, body.len() - split] {
            info.extend_from_slice(&(size as u32).to_be_bytes());
            info.extend_from_slice(&(size as u32).to_be_bytes());
            info.extend_from_slice(&0u16.to_be_bytes());
        }
        info.extend_from_slice(&2u32.to_be_bytes());
        for (offset, size, entry) in [
            (0, assets.len(), "CAB-1\0"),
            (assets.len(), resource.len(), "CAB-1.resource\0"),
        ] {
            info.extend_from_slice(&(offset as u64).to_be_bytes());
            info.extend_from_slice(&(size as u64).to_be_bytes());
            info.extend_from_slice(&0u32.to_be_bytes());
            info.extend_from_slice(entry.as_bytes());
        }

        let mut file = b"UnityFS\0".to_vec();
        file.extend_from_slice(&6u32.to_be_bytes());
        file.extend_from_slice(b"5.x.x\02022.3.62f2\0");
        file.extend_from_slice(&0i64.to_be_bytes());
        file.extend_from_slice(&(info.len() as u32).to_be_bytes());
        file.extend_from_slice(&(info.len() as u32).to_be_bytes());
        file.extend_from_slice(&0x40u32.to_be_bytes());
        file.extend_from_slice(&info);
        file.extend_from_slice(&body);

        let path = std::env::temp_dir().join(format!("{name}-{}.bundle", std::process::id()));
        std::fs::write(&path, file).unwrap();
        path
    }

    #[test]
    fn raw_blocks_load_only_the_serialized_file() {
        let assets: Vec<u8> = (0..300u32).map(|i| (i % 251) as u8).collect();
        let resource: Vec<u8> = (0..5000u32).map(|i| (i % 239) as u8).collect();
        // 첫 블록이 SerializedFile을 지나 리소스 중간까지 이어진다
        let path = write_bundle("raw-blocks", &assets, &resource, 1300);
        let bundle = UnityBundle::open_assets_only(&path).unwrap();
        assert_eq!(bundle.data, assets);

        // 블록 안, 블록 경계, 메모리와 파일의 경계, 끝
        for (offset, size) in [(0, 10), (990, 20), (0, 5000), (4999, 1)] {
            let got = bundle.read_resource_bytes("CAB-1.resource", offset as u64, size as u64);
            assert_eq!(got.as_deref(), Some(&resource[offset..offset + size]));
        }
        assert!(bundle.read_resource_bytes("CAB-1.resource", 4999, 2).is_none());
        let all = [&assets[..], &resource[..]].concat();
        assert_eq!(bundle.read_uncompressed_range(290, 1100).unwrap(), all[290..1390]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn truncated_raw_block_is_an_error() {
        let path = write_bundle("raw-short", &[7; 100], &[8; 100], 150);
        let bundle = UnityBundle::open_assets_only(&path).unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(file.metadata().unwrap().len() - 20).unwrap();
        drop(file);
        assert!(bundle.read_resource_bytes("CAB-1.resource", 0, 80).is_some());
        assert!(bundle.read_resource_bytes("CAB-1.resource", 0, 100).is_none());
        let _ = std::fs::remove_file(path);
    }
}
