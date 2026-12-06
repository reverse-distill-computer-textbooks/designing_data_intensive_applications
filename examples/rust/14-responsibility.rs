fn metrics(truth: &[bool], pred: &[bool]) -> (f64, Option<f64>) {
    assert!(!truth.is_empty() && truth.len() == pred.len());
    let correct = truth.iter().zip(pred).filter(|(a,p)| a == p).count();
    let false_pos = truth.iter().zip(pred).filter(|&(&a,&p)| !a && p).count();
    let negatives = truth.iter().filter(|&&a| !a).count();
    (correct as f64 / truth.len() as f64,
     (negatives > 0).then(|| false_pos as f64 / negatives as f64))
}
fn main() {
    let truth = [true,true,true,true,true,false,false,false,false,false];
    assert_eq!(metrics(&truth, &[true,true,true,true,true,true,false,false,false,false]), (0.9, Some(0.2)));
    assert_eq!(metrics(&truth, &[false,true,true,true,true,false,false,false,false,false]), (0.9, Some(0.0)));
    assert_eq!(metrics(&[true], &[true]), (1.0, None));
    println!("Both groups: 90% accuracy; FPR 20% and 0%.");
}
