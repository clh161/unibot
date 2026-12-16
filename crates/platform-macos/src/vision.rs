use crate::vision_bounds;
use anyhow::{Result, anyhow, ensure};
use image::{ImageFormat, RgbaImage};
use objc2::{AnyThread, ClassType, rc::autoreleasepool};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
};
use std::io::Cursor;
use unibot_core::TextLine;

pub fn recognize(image: &RgbaImage) -> Result<Vec<TextLine>> {
    ensure!(!image.is_empty(), "Cannot recognize an empty image");
    let started = std::time::Instant::now();
    let timings = std::env::var_os("UNIBOT_TIMINGS").is_some();
    autoreleasepool(|_| {
        let mut encoded = Cursor::new(Vec::new());
        image.write_to(&mut encoded, ImageFormat::Png)?;
        if timings {
            eprintln!("OCR PNG encoding: {:?}", started.elapsed());
        }
        let data = NSData::with_bytes(encoded.get_ref());
        let handler = VNImageRequestHandler::initWithData_options(
            VNImageRequestHandler::alloc(),
            &data,
            &NSDictionary::new(),
        );
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        request.setUsesLanguageCorrection(false);
        request.setRecognitionLanguages(&NSArray::from_retained_slice(&[NSString::from_str(
            "en-US",
        )]));
        let requests: objc2::rc::Retained<NSArray<VNRequest>> =
            NSArray::from_slice(&[request.as_super().as_super()]);
        handler
            .performRequests_error(&requests)
            .map_err(|error| anyhow!("Apple Vision OCR failed: {error}"))?;
        if timings {
            eprintln!("OCR request completed: {:?}", started.elapsed());
        }
        let mut lines = Vec::new();
        if let Some(observations) = request.results() {
            for observation in observations.iter() {
                let candidates = observation.topCandidates(1);
                if let Some(candidate) = candidates.firstObject() {
                    // SAFETY: VNRecognizedTextObservation inherits normalized
                    // image bounds; its request has completed synchronously.
                    let bounds = unsafe { observation.boundingBox() };
                    if let Ok(bounds) = vision_bounds(
                        bounds.origin.x,
                        bounds.origin.y,
                        bounds.size.width,
                        bounds.size.height,
                    ) {
                        lines.push(TextLine {
                            text: candidate.string().to_string(),
                            bounds,
                            confidence: candidate.confidence(),
                        });
                    }
                }
            }
        }
        Ok(lines)
    })
}
