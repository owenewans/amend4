use flate2::Crc;

const FILE: u32 = 0x0403_4b50;
const LISTED: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;

const VERSION: u16 = 20;
const DAY: u16 = 0x21;

pub fn pack(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut packed = Vec::new();
    let mut list = Vec::new();

    for (name, bytes) in files {
        let start = packed.len() as u32;
        let about = about(name, bytes);

        packed.extend(FILE.to_le_bytes());
        packed.extend(&about);
        packed.extend(name.as_bytes());
        packed.extend(bytes);

        list.extend(LISTED.to_le_bytes());
        list.extend(VERSION.to_le_bytes());
        list.extend(&about);
        list.extend([0; 10]);
        list.extend(start.to_le_bytes());
        list.extend(name.as_bytes());
    }

    let start = packed.len() as u32;
    let count = (files.len() as u16).to_le_bytes();

    packed.extend(&list);
    packed.extend(END.to_le_bytes());
    packed.extend([0; 4]);
    packed.extend(count);
    packed.extend(count);
    packed.extend((list.len() as u32).to_le_bytes());
    packed.extend(start.to_le_bytes());
    packed.extend([0; 2]);

    packed
}

fn about(name: &str, bytes: &[u8]) -> Vec<u8> {
    let mut sum = Crc::new();

    sum.update(bytes);

    let size = (bytes.len() as u32).to_le_bytes();

    let mut about = Vec::new();

    for short in [VERSION, 0, 0, 0, DAY] {
        about.extend(short.to_le_bytes());
    }

    about.extend(sum.sum().to_le_bytes());
    about.extend(size);
    about.extend(size);
    about.extend((name.len() as u16).to_le_bytes());
    about.extend([0; 2]);

    about
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_of_one_file_is_laid_out_as_everybody_reads_it() {
        let packed = pack(&[("a", b"123456789".to_vec())]);

        let number = |at: usize| u32::from_le_bytes(packed[at..at + 4].try_into().unwrap());

        assert_eq!((number(0), number(14), number(18), number(22)), (FILE, 0xcbf4_3926, 9, 9));
        assert_eq!(&packed[30..40], b"a123456789");
        assert_eq!(number(40), LISTED);
        assert_eq!(number(packed.len() - 22), END);
        assert_eq!((number(packed.len() - 10), number(packed.len() - 6)), (47, 40));
        assert_eq!(packed.len(), 40 + 47 + 22);
    }
}
