//! 곡마다 하나씩 있는 게임의 곡 정보(`data.unity3d`의 `level*` 안 MonoBehaviour)에서 제목·아티스트·난이도와 자켓을 읽는다.
//! 음원 파일 이름에서 얻는 제목보다 정확하고, 채보 번들(`_track`)에 커버가 없는 곡(120곡 중 33곡)도 자켓이 나온다.

use std::collections::HashMap;
use std::path::Path;

use crate::jackets::reader::Reader;
use crate::jackets::{some_text, AssetFile, JacketRef, ListRow, SongInfo};
use crate::models::SongEntry;

const MAX_TRACK_BYTES: usize = 16 * 1024;

#[derive(Debug, PartialEq)]
struct Track {
    id: String,
    info: SongInfo,
    /// 자켓이 든 파일 번호와 PathId. 파일 번호가 0이면 곡 정보와 같은 파일이다.
    jacket: (i32, i64),
}

/// 곡 목록에 보일 제목과 자켓을 채운다. 채보 번들에 커버가 있으면 그 그림을 쓴다.
pub fn apply(songs: &mut [SongEntry], bundle_path: &Path) {
    let data = bundle_path
        .ancestors()
        .map(|dir| dir.join("data.unity3d"))
        .find(|path| path.is_file());
    let mut tracks = HashMap::new();
    if let Some(Err(e)) = data
        .as_ref()
        .map(|path| load(path, songs.len(), &mut tracks))
    {
        eprintln!("[deflate] 곡 정보를 읽지 못했습니다: {e}"); // 음원 파일 이름으로 보여 준다.
    }
    for song in songs {
        let (found, jacket) = tracks
            .remove(&song.id.to_lowercase())
            .map_or((None, None), |(info, jacket)| (Some(info), jacket));
        let cover = song
            .cover_path_id
            .map(|id| JacketRef::new(&song.bundle_path, format!("#{id}")));
        song.row = ListRow::song(
            &song.id,
            &song.title,
            song.charts.len(),
            found,
            cover.or(jacket),
        );
    }
}

fn load(
    path: &Path,
    expected: usize,
    tracks: &mut HashMap<String, (SongInfo, Option<JacketRef>)>,
) -> Result<(), String> {
    let mut file = AssetFile::open(path)?;
    for level in file
        .entry_names()
        .into_iter()
        .filter(|name| name.starts_with("level"))
    {
        let mut found = Vec::new();
        file.read_behaviours(Some(&level), MAX_TRACK_BYTES, |data| {
            found.extend(parse(data));
            true
        })?;
        for Track {
            id,
            info,
            jacket: (file_id, path_id),
        } in found
        {
            let holder = if file_id == 0 {
                Some(level.clone())
            } else {
                file.referenced_file(&level, file_id)
            };
            let jacket = holder
                .filter(|_| path_id != 0)
                .map(|name| JacketRef::new(path, format!("{name}#{path_id}")));
            tracks.entry(id.to_lowercase()).or_insert((info, jacket));
        }
        if tracks.len() >= expected {
            break; // 같은 정보가 화면마다 되풀이된다.
        }
    }
    Ok(())
}

/// 이름(비어 있음), 곡 고유 번호, 0 또는 1인 표시(119곡 중 49곡이 1), 앨범 번호, 제목, 정렬 글자, 아티스트, 앨범, 음반사, 채보, 그림, 자켓, 표시 글자(대개 비어 있음),
/// 주소, 채보 경로와 난이도 3쌍 순서다. 곡 정보가 아니면 `None`.
fn parse(data: &[u8]) -> Option<Track> {
    if data.get(4) != Some(&36) || data.get(16) != Some(&b'-') {
        return None; // 고유 번호는 36글자
    }
    let read = || -> Result<Option<Track>, String> {
        let mut r = Reader::new(data);
        for _ in 0..2 {
            r.text()?; // 이름, 고유 번호
        }
        r.skip(4)?; // 표시. 글자로 읽으면 1인 곡에서 뒤가 모두 어긋난다.
        r.text()?; // 앨범 번호
        let title = some_text(&r.text()?);
        r.text()?; // 정렬 글자
        let artist = some_text(&r.text()?);
        for _ in 0..4 {
            r.text()?; // 앨범, 음반사, 채보, 그림
        }
        let jacket = r.pointer()?;
        r.text()?; // 표시 글자. "FUN"이나 다른 곡의 고유 번호가 든 곡이 3곡 있다.
        r.text()?; // 주소

        let mut id = None;
        let mut levels = Vec::new();
        for _ in 0..3 {
            let (chart, level) = (r.text()?, r.i32()?);
            if let Some((track, _)) = chart
                .strip_prefix("_track/")
                .and_then(|path| path.split_once('/'))
            {
                id.get_or_insert_with(|| track.to_string());
                levels.push(level.to_string());
            }
        }
        let info = title.map(|title| SongInfo {
            title,
            artist,
            level: some_text(&levels.join(" / ")),
        });
        Ok(id.zip(info).map(|(id, info)| Track { id, info, jacket }))
    };
    read().ok()? // 모양이 비슷한 다른 자료면 중간에 어긋난다.
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jackets::reader::Bytes;

    const GUID: &str = "01234567-89ab-cdef-0123-456789abcdef";

    fn track(flag: i32, mark: &str, title: &str) -> Vec<u8> {
        let mut bytes = Bytes::default()
            .text("")
            .text(GUID)
            .int(flag)
            .text("1")
            .text(title)
            .text("T")
            .text("LLABB / ANK");
        for name in ["앨범", "음반사", "채보", "그림"] {
            bytes = bytes.text(name);
        }
        bytes
            .pointer(2, 217)
            .text(mark)
            .text("https://example.invalid")
            .text("_track/003/ez")
            .int(2)
            .text("")
            .int(0)
            .text("_track/003/hd")
            .int(6)
            .0
    }

    #[test]
    fn track_info_is_read_in_order() {
        let info = SongInfo {
            title: "银河广播".into(),
            artist: Some("LLABB / ANK".into()),
            level: Some("2 / 6".into()),
        };
        for (flag, mark) in [(0, ""), (1, "FUN")] {
            let expected = Track {
                id: "003".into(),
                info: info.clone(),
                jacket: (2, 217),
            };
            assert_eq!(parse(&track(flag, mark, "银河广播")), Some(expected));
        }
    }

    #[test]
    fn other_data_is_ignored() {
        assert_eq!(parse(&track(0, "", "")), None);
        let cut = track(0, "", "제목");
        assert_eq!(parse(&cut[..cut.len() - 6]), None);
        assert_eq!(parse(&Bytes::default().text("이름").int(1).0), None);
        assert_eq!(parse(&[]), None);
    }

    #[test]
    fn real_songs_have_titles_and_jackets() {
        let path = crate::bundle_service::DEFAULT_GAME_PATH;
        if crate::bundle_service::find_main_bundle(path).is_none() {
            return;
        }
        let (_, songs) = crate::bundle_service::open_library_bundle(path).unwrap();
        crate::jackets::check_rows(songs.iter().map(|s| &s.row));
        assert!(songs.iter().all(|s| s.row.jacket.is_some()
            && s.row
                .info
                .as_ref()
                .is_some_and(|info| info.starts_with("Lv"))));
    }
}
