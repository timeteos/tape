#[derive(Copy, Clone)]
pub struct Track;

struct FeistelTrackGenerator;

impl FeistelTrackGenerator {
    pub fn take(&mut self, n: usize) -> Vec<Track> {
        todo!()
    }

    pub fn next(&mut self) -> Option<Track> {
        todo!()
    }
}

struct TrackList {
    playing: Option<Track>,
    history: Vec<Track>,
    added: Vec<Track>, // carefull, its reversed
    generated: Vec<Track>,
    generator: FeistelTrackGenerator,
}

enum At {
    History,
    Added,
    Generated,
}

// generate a permutation of the tracks
// swap elements inside it
// add new tracks for ""

impl TrackList {
    pub fn new() -> Self {
        let mut generator = FeistelTrackGenerator {};
        let generated = generator.take(100);
        Self {
            playing: None,
            history: vec![],
            added: vec![],
            generated: generated,
            generator: generator,
        }
    }

    pub fn move_track(&mut self, i: (usize, At), j: (usize, At)) {}

    pub fn add_next(&mut self, added: Track) {
        self.added.push(added);
    }

    pub fn add_later(&mut self, added: Track) {
        self.added.insert(0, added);
    }

    pub fn next(&mut self) -> Option<Track> {
        self.added.pop().or_else(|| match self.generator.next() {
            Some(inserted) => {
                let returned = self.generated.shift_left([inserted])[0];
                match self.playing {
                    Some(playing) => self.history.push(playing),
                    None => (),
                }
                self.playing = Some(returned.clone());
                Some(returned)
            }
            None => {
                let returned = self.generated.try_remove(0);
                match self.playing {
                    Some(playing) => self.history.push(playing),
                    None => (),
                }
                self.playing = returned.clone();
                returned
            }
        })
    }

    pub fn previous(&mut self) -> Option<Track> {
        todo!()
    }

    // when the user clicks on a track *inside the tracklist*
    pub fn click(&mut self, index: usize, at: At) {
        match at {
            At::History => match self.history.as_slice() {
                [] => panic!("can't click the history if it's empty"),
                [one] => {
                    assert_eq!(index, 0);
                    self.added.push(
                        self.playing
                            .expect("you can't have an history if nothing's playing"),
                    );
                    self.playing = Some(*one);
                }
                [..] => {
                    let mut new = self.history.split_off(index + 1);
                    let playing = self.history.pop();
                    self.added.push(
                        self.playing
                            .expect("you can't have an history if nothing's playing"),
                    );
                    new.reverse();
                    self.added.extend_from_slice(&new);
                    self.playing = playing;
                }
            },
            At::Added => {
                if let Some(x) = self.playing {
                    self.history.push(x);
                }
                match self.added.as_slice() {
                    [] => panic!("can't click the history if it's empty"),
                    [one] => {
                        self.playing = Some(*one);
                        self.added.clear();
                    },
                    [..] => {
                        // index in param is the index in the UI, not the internal added vec
                        // there is an index bug around here
                        let index = self.added.len() - (index + 1);
                        let mut before = self.added.split_off(index);
                        self.playing = before.pop();
                        self.history.extend_from_slice(&self.added);
                    }
                }
                
            }
            At::Generated => {
                if let Some(x) = self.playing {
                    self.history.push(x);
                }
                self.history.extend_from_slice(&self.added);
                self.added.clear();
                let mut before = self.generated.split_off(index + 1);
                self.playing = before.pop();
                self.history.extend_from_slice(&before);
            }
        }
    }

    // this does not affect the tracklist
    pub fn play_now(&mut self, track: Track) {
        match self.playing {
            None => self.playing = Some(Track),
            Some(current) => {
                self.history.push(current);
                self.playing = Some(track);
            }
        }
    }
}
