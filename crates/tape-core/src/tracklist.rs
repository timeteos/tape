// #[derive(Copy, Clone)]
// pub struct Track;

// struct FeistelTrackGenerator;

// impl FeistelTrackGenerator {
//     pub fn take(&mut self, n: usize) -> Vec<Track> {
//         todo!()
//     }

//     pub fn next(&mut self) -> Option<Track> {
//         todo!()
//     }
// }

// struct TrackList {
//     playing: Option<Track>,
//     history: Vec<Track>,
//     added: Vec<Track>, // carefull, its reversed
//     generated: Vec<Track>,
//     generator: FeistelTrackGenerator,
// }

// enum At {
//     History,
//     Added,
//     Generated,
// }

// // generate a permutation of the tracks
// // swap elements inside it
// // add new tracks for ""

// impl TrackList {
//     pub fn new() -> Self {
//         let mut generator = FeistelTrackGenerator {};
//         let generated = generator.take(100);
//         Self {
//             playing: None,
//             history: vec![],
//             added: vec![],
//             generated: generated,
//             generator: generator,
//         }
//     }

//     pub fn move_track(&mut self, i: usize, j: usize) {}

//     pub fn add_next(&mut self, added: Track) {
//         self.added.push(added);
//     }

//     pub fn add_later(&mut self, added: Track) {
//         self.added.insert(0, added);
//     }

//     pub fn next(&mut self) -> Option<Track> {
//         self.added.pop().or_else(|| match self.generator.next() {
//             Some(inserted) => {
//                 let returned = self.generated.shift_left([inserted])[0];
//                 match self.playing {
//                     Some(playing) => self.history.push(playing),
//                     None => (),
//                 }
//                 self.playing = Some(returned.clone());
//                 Some(returned)
//             }
//             None => {
//                 let returned = self.generated.try_remove(0);
//                 match self.playing {
//                     Some(playing) => self.history.push(playing),
//                     None => (),
//                 }
//                 self.playing = returned.clone();
//                 returned
//             }
//         })
//     }

//     pub fn previous(&mut self) -> Option<Track> {
//         todo!()
//     }

//     pub fn click(&mut self, index: usize, at: At) {
//         match at {
//             At::History => {
//                 if index < self.history.len() - 2 {
//                     let mut new = self.history.split_off(index + 1);
//                     let playing = self.history.pop();
//                     new.extend_from_slice(&self.added);
//                     new.push(
//                         self.playing
//                             .expect("you can't have an history if nothing's playing"),
//                     );
//                     new.extend_from_slice(&self.generated);
//                     self.added.clear();
//                     self.generated = new;
//                     self.playing = playing;
//                 } else {
                    
//                 }
//             }
//             At::Added => {
                
//             }
//             At::Generated => {}
//         }
//     }
// }
