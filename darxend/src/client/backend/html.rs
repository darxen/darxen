use crate::client::*;
use anyhow::{anyhow, Error};
use chrono::DateTime;
use scraper::{ElementRef, Html, Selector};

#[derive(Debug)]
pub struct Client;

impl Client {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait::async_trait]
impl DataSource for Client {
    async fn list(&mut self, source: &SourceId) -> Result<Listing, Error> {
        let _ = source;

        let full_listing = parse_listing("")?;

        Ok(full_listing.listing)
    }
}

#[derive(Debug)]
struct Entry {
    seq: Seq,
    time: FileTime,
}

#[derive(Debug)]
struct FullListing {
    entries: Vec<Entry>,
    listing: Listing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileId {
    Seq(Seq),
    Last,
}

fn parse_filename(raw: &str) -> Result<FileId, Error> {
    let id = raw.strip_prefix("sn.").ok_or(anyhow!("bad filename"))?;

    Ok(if id == "last" {
        FileId::Last
    } else {
        FileId::Seq(Seq(id.parse()?))
    })
}

fn parse_row(row: ElementRef) -> Result<Option<(FileId, FileTime)>, Error> {
    let select_col = Selector::parse("td").unwrap();
    let select_link = Selector::parse("a").unwrap();

    let mut cells = row.select(&select_col);

    let id = if let Some(name) = cells.next() {
        if let Some(link) = name.select(&select_link).next() {
            let display_name = link.inner_html();
            let filename = if let Some(name) = link.value().attr("href") {
                name
            } else {
                return Ok(None);
            };

            if display_name == "Parent Directory" {
                return Ok(None);
            }

            parse_filename(filename)?
        } else {
            return Ok(None);
        }
    } else {
        return Ok(None);
    };

    let time = if let Some(time) = cells.next() {
        let time = time.inner_html();
        let time = time.trim();

        let raw = chrono::NaiveDateTime::parse_from_str(time, "%d-%b-%Y %H:%M")?;
        DateTime::from_utc(raw, Utc)
    } else {
        return Ok(None);
    };

    Ok(Some((id, time)))
}

#[allow(dead_code)]
fn parse_listing(raw: &str) -> Result<FullListing, Error> {
    let doc = Html::parse_document(raw);

    let select_row = Selector::parse("tr").unwrap();

    let mut entries = vec![];
    let mut max = None;
    let mut latest_time = None;
    let mut earliest_time = None;

    for row in doc.select(&select_row) {
        let (id, time) = match parse_row(row)? {
            Some((id, time)) => (id, time),
            None => continue,
        };

        match id {
            FileId::Last => {
                latest_time = Some(time);
            }
            FileId::Seq(seq) => {
                entries.push(Entry { seq, time });

                if *max.get_or_insert(seq) < seq {
                    max = Some(seq);
                }

                if *earliest_time.get_or_insert(time) > time {
                    earliest_time = Some(time);
                }
            }
        }
    }

    // perhaps this shouldn't depend on an sn.last entry and just take the max() of times?
    let latest_time = latest_time.ok_or(anyhow!("listing did not contain 'sn.last' entry"))?;
    let mut latest = None;
    for entry in &entries {
        if entry.time == latest_time {
            latest = Some(entry.seq);
        }
    }

    let latest = latest.ok_or(anyhow!("no entry had the same time as 'sn.last'"))?;

    let earliest_time = earliest_time.ok_or(anyhow!("listing did not contain any entries"))?;
    let max = max.ok_or(anyhow!("listing did not contain any entries"))?;

    Ok(FullListing {
        entries,
        listing: Listing {
            latest,
            max,
            latest_time,
            earliest_time,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_static_listing() {
        let listing = parse_listing(STATIC_LISTING).unwrap();

        println!("{:#?}", listing);
    }

    const STATIC_LISTING: &'static str = r#"<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 3.2 Final//EN">
<html>
 <head>
  <title>Index of /SL.us008001/DF.of/DC.radar/DS.p19r0/SI.kdax</title>
 </head>
 <body>
<h1>Index of /SL.us008001/DF.of/DC.radar/DS.p19r0/SI.kdax</h1>
<table><tr><th><a href="?C=N;O=D">Name</a></th><th><a href="?C=M;O=A">Last modified</a></th><th><a href="?C=S;O=A">Size</a></th></tr><tr><th colspan="3"><hr></th></tr>
<tr><td><a href="/SL.us008001/DF.of/DC.radar/DS.p19r0/">Parent Directory</a></td><td>&nbsp;</td><td align="right">  - </td></tr>
<tr><td><a href="sn.0000">sn.0000</a></td><td align="right">04-Jan-2021 14:33  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0001">sn.0001</a></td><td align="right">04-Jan-2021 14:38  </td><td align="right"> 20K</td></tr>
<tr><td><a href="sn.0002">sn.0002</a></td><td align="right">04-Jan-2021 14:42  </td><td align="right"> 20K</td></tr>
<tr><td><a href="sn.0003">sn.0003</a></td><td align="right">04-Jan-2021 14:46  </td><td align="right"> 20K</td></tr>
<tr><td><a href="sn.0004">sn.0004</a></td><td align="right">04-Jan-2021 14:50  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0005">sn.0005</a></td><td align="right">04-Jan-2021 14:54  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0006">sn.0006</a></td><td align="right">04-Jan-2021 14:58  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0007">sn.0007</a></td><td align="right">04-Jan-2021 15:02  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0008">sn.0008</a></td><td align="right">04-Jan-2021 15:07  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0009">sn.0009</a></td><td align="right">04-Jan-2021 15:11  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0010">sn.0010</a></td><td align="right">04-Jan-2021 15:15  </td><td align="right"> 22K</td></tr>
<tr><td><a href="sn.0011">sn.0011</a></td><td align="right">04-Jan-2021 15:19  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0012">sn.0012</a></td><td align="right">04-Jan-2021 15:23  </td><td align="right"> 24K</td></tr>
<tr><td><a href="sn.0013">sn.0013</a></td><td align="right">04-Jan-2021 15:28  </td><td align="right"> 24K</td></tr>
<tr><td><a href="sn.0014">sn.0014</a></td><td align="right">04-Jan-2021 15:32  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0015">sn.0015</a></td><td align="right">04-Jan-2021 15:36  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0016">sn.0016</a></td><td align="right">04-Jan-2021 15:40  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0017">sn.0017</a></td><td align="right">04-Jan-2021 15:44  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0018">sn.0018</a></td><td align="right">04-Jan-2021 15:48  </td><td align="right"> 24K</td></tr>
<tr><td><a href="sn.0019">sn.0019</a></td><td align="right">04-Jan-2021 15:52  </td><td align="right"> 24K</td></tr>
<tr><td><a href="sn.0020">sn.0020</a></td><td align="right">04-Jan-2021 15:57  </td><td align="right"> 24K</td></tr>
<tr><td><a href="sn.0021">sn.0021</a></td><td align="right">04-Jan-2021 16:01  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0022">sn.0022</a></td><td align="right">04-Jan-2021 16:05  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0023">sn.0023</a></td><td align="right">04-Jan-2021 16:09  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0024">sn.0024</a></td><td align="right">04-Jan-2021 16:13  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0025">sn.0025</a></td><td align="right">04-Jan-2021 16:17  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0026">sn.0026</a></td><td align="right">04-Jan-2021 16:22  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0027">sn.0027</a></td><td align="right">04-Jan-2021 16:26  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0028">sn.0028</a></td><td align="right">04-Jan-2021 16:30  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0029">sn.0029</a></td><td align="right">04-Jan-2021 16:34  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0030">sn.0030</a></td><td align="right">04-Jan-2021 16:38  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0031">sn.0031</a></td><td align="right">04-Jan-2021 16:42  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0032">sn.0032</a></td><td align="right">04-Jan-2021 16:46  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0033">sn.0033</a></td><td align="right">04-Jan-2021 16:51  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0034">sn.0034</a></td><td align="right">04-Jan-2021 16:55  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0035">sn.0035</a></td><td align="right">04-Jan-2021 16:59  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0036">sn.0036</a></td><td align="right">04-Jan-2021 17:03  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0037">sn.0037</a></td><td align="right">04-Jan-2021 17:07  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0038">sn.0038</a></td><td align="right">04-Jan-2021 17:11  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0039">sn.0039</a></td><td align="right">04-Jan-2021 17:15  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0040">sn.0040</a></td><td align="right">04-Jan-2021 17:20  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0041">sn.0041</a></td><td align="right">04-Jan-2021 17:24  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0042">sn.0042</a></td><td align="right">04-Jan-2021 17:28  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0043">sn.0043</a></td><td align="right">04-Jan-2021 17:32  </td><td align="right"> 24K</td></tr>
<tr><td><a href="sn.0044">sn.0044</a></td><td align="right">04-Jan-2021 17:36  </td><td align="right"> 24K</td></tr>
<tr><td><a href="sn.0045">sn.0045</a></td><td align="right">04-Jan-2021 17:40  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0046">sn.0046</a></td><td align="right">04-Jan-2021 17:44  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0047">sn.0047</a></td><td align="right">04-Jan-2021 17:49  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0048">sn.0048</a></td><td align="right">04-Jan-2021 17:53  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0049">sn.0049</a></td><td align="right">04-Jan-2021 17:57  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0050">sn.0050</a></td><td align="right">04-Jan-2021 18:01  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0051">sn.0051</a></td><td align="right">04-Jan-2021 18:05  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0052">sn.0052</a></td><td align="right">04-Jan-2021 18:09  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0053">sn.0053</a></td><td align="right">04-Jan-2021 18:13  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0054">sn.0054</a></td><td align="right">04-Jan-2021 18:18  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0055">sn.0055</a></td><td align="right">04-Jan-2021 18:22  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0056">sn.0056</a></td><td align="right">04-Jan-2021 18:26  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0057">sn.0057</a></td><td align="right">04-Jan-2021 18:30  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0058">sn.0058</a></td><td align="right">04-Jan-2021 18:34  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0059">sn.0059</a></td><td align="right">04-Jan-2021 18:38  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0060">sn.0060</a></td><td align="right">04-Jan-2021 18:43  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0061">sn.0061</a></td><td align="right">04-Jan-2021 18:47  </td><td align="right"> 24K</td></tr>
<tr><td><a href="sn.0062">sn.0062</a></td><td align="right">04-Jan-2021 18:51  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0063">sn.0063</a></td><td align="right">04-Jan-2021 18:55  </td><td align="right"> 24K</td></tr>
<tr><td><a href="sn.0064">sn.0064</a></td><td align="right">04-Jan-2021 18:59  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0065">sn.0065</a></td><td align="right">04-Jan-2021 19:03  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0066">sn.0066</a></td><td align="right">04-Jan-2021 19:08  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0067">sn.0067</a></td><td align="right">04-Jan-2021 19:12  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0068">sn.0068</a></td><td align="right">04-Jan-2021 19:16  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0069">sn.0069</a></td><td align="right">04-Jan-2021 19:20  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0070">sn.0070</a></td><td align="right">04-Jan-2021 19:24  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0071">sn.0071</a></td><td align="right">04-Jan-2021 19:28  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0072">sn.0072</a></td><td align="right">04-Jan-2021 19:33  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0073">sn.0073</a></td><td align="right">04-Jan-2021 19:37  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0074">sn.0074</a></td><td align="right">03-Jan-2021 23:25  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0075">sn.0075</a></td><td align="right">03-Jan-2021 23:32  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0076">sn.0076</a></td><td align="right">03-Jan-2021 23:39  </td><td align="right"> 27K</td></tr>
<tr><td><a href="sn.0077">sn.0077</a></td><td align="right">03-Jan-2021 23:46  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0078">sn.0078</a></td><td align="right">03-Jan-2021 23:53  </td><td align="right"> 27K</td></tr>
<tr><td><a href="sn.0079">sn.0079</a></td><td align="right">04-Jan-2021 00:00  </td><td align="right"> 27K</td></tr>
<tr><td><a href="sn.0080">sn.0080</a></td><td align="right">04-Jan-2021 00:07  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0081">sn.0081</a></td><td align="right">04-Jan-2021 00:14  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0082">sn.0082</a></td><td align="right">04-Jan-2021 00:21  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0083">sn.0083</a></td><td align="right">04-Jan-2021 00:27  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0084">sn.0084</a></td><td align="right">04-Jan-2021 00:34  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0085">sn.0085</a></td><td align="right">04-Jan-2021 00:41  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0086">sn.0086</a></td><td align="right">04-Jan-2021 00:48  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0087">sn.0087</a></td><td align="right">04-Jan-2021 00:55  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0088">sn.0088</a></td><td align="right">04-Jan-2021 01:01  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0089">sn.0089</a></td><td align="right">04-Jan-2021 01:08  </td><td align="right"> 25K</td></tr>
<tr><td><a href="sn.0090">sn.0090</a></td><td align="right">04-Jan-2021 01:15  </td><td align="right"> 24K</td></tr>
<tr><td><a href="sn.0091">sn.0091</a></td><td align="right">04-Jan-2021 01:22  </td><td align="right"> 24K</td></tr>
<tr><td><a href="sn.0092">sn.0092</a></td><td align="right">04-Jan-2021 01:29  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0093">sn.0093</a></td><td align="right">04-Jan-2021 01:36  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0094">sn.0094</a></td><td align="right">04-Jan-2021 01:42  </td><td align="right"> 26K</td></tr>
<tr><td><a href="sn.0095">sn.0095</a></td><td align="right">04-Jan-2021 01:49  </td><td align="right"> 27K</td></tr>
<tr><td><a href="sn.0096">sn.0096</a></td><td align="right">04-Jan-2021 01:56  </td><td align="right"> 27K</td></tr>
<tr><td><a href="sn.0097">sn.0097</a></td><td align="right">04-Jan-2021 02:02  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0098">sn.0098</a></td><td align="right">04-Jan-2021 02:09  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0099">sn.0099</a></td><td align="right">04-Jan-2021 02:16  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0100">sn.0100</a></td><td align="right">04-Jan-2021 02:22  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0101">sn.0101</a></td><td align="right">04-Jan-2021 02:29  </td><td align="right"> 29K</td></tr>
<tr><td><a href="sn.0102">sn.0102</a></td><td align="right">04-Jan-2021 02:36  </td><td align="right"> 29K</td></tr>
<tr><td><a href="sn.0103">sn.0103</a></td><td align="right">04-Jan-2021 02:43  </td><td align="right"> 29K</td></tr>
<tr><td><a href="sn.0104">sn.0104</a></td><td align="right">04-Jan-2021 02:49  </td><td align="right"> 29K</td></tr>
<tr><td><a href="sn.0105">sn.0105</a></td><td align="right">04-Jan-2021 02:56  </td><td align="right"> 29K</td></tr>
<tr><td><a href="sn.0106">sn.0106</a></td><td align="right">04-Jan-2021 03:03  </td><td align="right"> 29K</td></tr>
<tr><td><a href="sn.0107">sn.0107</a></td><td align="right">04-Jan-2021 03:09  </td><td align="right"> 29K</td></tr>
<tr><td><a href="sn.0108">sn.0108</a></td><td align="right">04-Jan-2021 03:16  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0109">sn.0109</a></td><td align="right">04-Jan-2021 03:23  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0110">sn.0110</a></td><td align="right">04-Jan-2021 03:29  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0111">sn.0111</a></td><td align="right">04-Jan-2021 03:36  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0112">sn.0112</a></td><td align="right">04-Jan-2021 03:43  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0113">sn.0113</a></td><td align="right">04-Jan-2021 03:50  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0114">sn.0114</a></td><td align="right">04-Jan-2021 03:57  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0115">sn.0115</a></td><td align="right">04-Jan-2021 04:03  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0116">sn.0116</a></td><td align="right">04-Jan-2021 04:10  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0117">sn.0117</a></td><td align="right">04-Jan-2021 04:17  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0118">sn.0118</a></td><td align="right">04-Jan-2021 04:24  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0119">sn.0119</a></td><td align="right">04-Jan-2021 04:30  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0120">sn.0120</a></td><td align="right">04-Jan-2021 04:37  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0121">sn.0121</a></td><td align="right">04-Jan-2021 04:44  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0122">sn.0122</a></td><td align="right">04-Jan-2021 04:50  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0123">sn.0123</a></td><td align="right">04-Jan-2021 04:57  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0124">sn.0124</a></td><td align="right">04-Jan-2021 05:04  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0125">sn.0125</a></td><td align="right">04-Jan-2021 05:10  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0126">sn.0126</a></td><td align="right">04-Jan-2021 05:17  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0127">sn.0127</a></td><td align="right">04-Jan-2021 05:24  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0128">sn.0128</a></td><td align="right">04-Jan-2021 05:33  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0129">sn.0129</a></td><td align="right">04-Jan-2021 05:39  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0130">sn.0130</a></td><td align="right">04-Jan-2021 05:46  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0131">sn.0131</a></td><td align="right">04-Jan-2021 05:53  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0132">sn.0132</a></td><td align="right">04-Jan-2021 06:00  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0133">sn.0133</a></td><td align="right">04-Jan-2021 06:07  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0134">sn.0134</a></td><td align="right">04-Jan-2021 06:14  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0135">sn.0135</a></td><td align="right">04-Jan-2021 06:21  </td><td align="right"> 28K</td></tr>
<tr><td><a href="sn.0136">sn.0136</a></td><td align="right">04-Jan-2021 06:28  </td><td align="right"> 29K</td></tr>
<tr><td><a href="sn.0137">sn.0137</a></td><td align="right">04-Jan-2021 06:35  </td><td align="right"> 29K</td></tr>
<tr><td><a href="sn.0138">sn.0138</a></td><td align="right">04-Jan-2021 06:41  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0139">sn.0139</a></td><td align="right">04-Jan-2021 06:46  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0140">sn.0140</a></td><td align="right">04-Jan-2021 06:50  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0141">sn.0141</a></td><td align="right">04-Jan-2021 06:55  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0142">sn.0142</a></td><td align="right">04-Jan-2021 06:59  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0143">sn.0143</a></td><td align="right">04-Jan-2021 07:03  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0144">sn.0144</a></td><td align="right">04-Jan-2021 07:07  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0145">sn.0145</a></td><td align="right">04-Jan-2021 07:11  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0146">sn.0146</a></td><td align="right">04-Jan-2021 07:15  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0147">sn.0147</a></td><td align="right">04-Jan-2021 07:19  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0148">sn.0148</a></td><td align="right">04-Jan-2021 07:24  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0149">sn.0149</a></td><td align="right">04-Jan-2021 07:28  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0150">sn.0150</a></td><td align="right">04-Jan-2021 07:32  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0151">sn.0151</a></td><td align="right">04-Jan-2021 07:36  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0152">sn.0152</a></td><td align="right">04-Jan-2021 07:40  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0153">sn.0153</a></td><td align="right">04-Jan-2021 07:44  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0154">sn.0154</a></td><td align="right">04-Jan-2021 07:49  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0155">sn.0155</a></td><td align="right">04-Jan-2021 07:53  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0156">sn.0156</a></td><td align="right">04-Jan-2021 07:57  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0157">sn.0157</a></td><td align="right">04-Jan-2021 08:01  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0158">sn.0158</a></td><td align="right">04-Jan-2021 08:05  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0159">sn.0159</a></td><td align="right">04-Jan-2021 08:09  </td><td align="right"> 20K</td></tr>
<tr><td><a href="sn.0160">sn.0160</a></td><td align="right">04-Jan-2021 08:14  </td><td align="right"> 20K</td></tr>
<tr><td><a href="sn.0161">sn.0161</a></td><td align="right">04-Jan-2021 08:18  </td><td align="right"> 20K</td></tr>
<tr><td><a href="sn.0162">sn.0162</a></td><td align="right">04-Jan-2021 08:22  </td><td align="right"> 20K</td></tr>
<tr><td><a href="sn.0163">sn.0163</a></td><td align="right">04-Jan-2021 08:26  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0164">sn.0164</a></td><td align="right">04-Jan-2021 08:30  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0165">sn.0165</a></td><td align="right">04-Jan-2021 08:34  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0166">sn.0166</a></td><td align="right">04-Jan-2021 08:39  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0167">sn.0167</a></td><td align="right">04-Jan-2021 08:43  </td><td align="right"> 22K</td></tr>
<tr><td><a href="sn.0168">sn.0168</a></td><td align="right">04-Jan-2021 08:47  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0169">sn.0169</a></td><td align="right">04-Jan-2021 08:51  </td><td align="right"> 22K</td></tr>
<tr><td><a href="sn.0170">sn.0170</a></td><td align="right">04-Jan-2021 08:55  </td><td align="right"> 22K</td></tr>
<tr><td><a href="sn.0171">sn.0171</a></td><td align="right">04-Jan-2021 08:59  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0172">sn.0172</a></td><td align="right">04-Jan-2021 09:03  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0173">sn.0173</a></td><td align="right">04-Jan-2021 09:08  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0174">sn.0174</a></td><td align="right">04-Jan-2021 09:12  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0175">sn.0175</a></td><td align="right">04-Jan-2021 09:16  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0176">sn.0176</a></td><td align="right">04-Jan-2021 09:20  </td><td align="right"> 23K</td></tr>
<tr><td><a href="sn.0177">sn.0177</a></td><td align="right">04-Jan-2021 09:24  </td><td align="right"> 22K</td></tr>
<tr><td><a href="sn.0178">sn.0178</a></td><td align="right">04-Jan-2021 09:28  </td><td align="right"> 22K</td></tr>
<tr><td><a href="sn.0179">sn.0179</a></td><td align="right">04-Jan-2021 09:33  </td><td align="right"> 22K</td></tr>
<tr><td><a href="sn.0180">sn.0180</a></td><td align="right">04-Jan-2021 09:37  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0181">sn.0181</a></td><td align="right">04-Jan-2021 09:41  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0182">sn.0182</a></td><td align="right">04-Jan-2021 09:45  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0183">sn.0183</a></td><td align="right">04-Jan-2021 09:49  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0184">sn.0184</a></td><td align="right">04-Jan-2021 09:53  </td><td align="right"> 20K</td></tr>
<tr><td><a href="sn.0185">sn.0185</a></td><td align="right">04-Jan-2021 09:57  </td><td align="right"> 20K</td></tr>
<tr><td><a href="sn.0186">sn.0186</a></td><td align="right">04-Jan-2021 10:02  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0187">sn.0187</a></td><td align="right">04-Jan-2021 10:06  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0188">sn.0188</a></td><td align="right">04-Jan-2021 10:10  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0189">sn.0189</a></td><td align="right">04-Jan-2021 10:14  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0190">sn.0190</a></td><td align="right">04-Jan-2021 10:18  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0191">sn.0191</a></td><td align="right">04-Jan-2021 10:22  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0192">sn.0192</a></td><td align="right">04-Jan-2021 10:26  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0193">sn.0193</a></td><td align="right">04-Jan-2021 10:31  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0194">sn.0194</a></td><td align="right">04-Jan-2021 10:35  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0195">sn.0195</a></td><td align="right">04-Jan-2021 10:39  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0196">sn.0196</a></td><td align="right">04-Jan-2021 10:43  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0197">sn.0197</a></td><td align="right">04-Jan-2021 10:47  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0198">sn.0198</a></td><td align="right">04-Jan-2021 10:51  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0199">sn.0199</a></td><td align="right">04-Jan-2021 10:56  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0200">sn.0200</a></td><td align="right">04-Jan-2021 11:00  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0201">sn.0201</a></td><td align="right">04-Jan-2021 11:04  </td><td align="right"> 20K</td></tr>
<tr><td><a href="sn.0202">sn.0202</a></td><td align="right">04-Jan-2021 11:08  </td><td align="right"> 20K</td></tr>
<tr><td><a href="sn.0203">sn.0203</a></td><td align="right">04-Jan-2021 11:12  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0204">sn.0204</a></td><td align="right">04-Jan-2021 11:16  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0205">sn.0205</a></td><td align="right">04-Jan-2021 11:21  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0206">sn.0206</a></td><td align="right">04-Jan-2021 11:25  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0207">sn.0207</a></td><td align="right">04-Jan-2021 11:29  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0208">sn.0208</a></td><td align="right">04-Jan-2021 11:33  </td><td align="right"> 21K</td></tr>
<tr><td><a href="sn.0209">sn.0209</a></td><td align="right">04-Jan-2021 11:37  </td><td align="right"> 20K</td></tr>
<tr><td><a href="sn.0210">sn.0210</a></td><td align="right">04-Jan-2021 11:41  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0211">sn.0211</a></td><td align="right">04-Jan-2021 11:45  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0212">sn.0212</a></td><td align="right">04-Jan-2021 11:50  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0213">sn.0213</a></td><td align="right">04-Jan-2021 11:54  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0214">sn.0214</a></td><td align="right">04-Jan-2021 11:58  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0215">sn.0215</a></td><td align="right">04-Jan-2021 12:02  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0216">sn.0216</a></td><td align="right">04-Jan-2021 12:06  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0217">sn.0217</a></td><td align="right">04-Jan-2021 12:10  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0218">sn.0218</a></td><td align="right">04-Jan-2021 12:14  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0219">sn.0219</a></td><td align="right">04-Jan-2021 12:19  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0220">sn.0220</a></td><td align="right">04-Jan-2021 12:23  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0221">sn.0221</a></td><td align="right">04-Jan-2021 12:27  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0222">sn.0222</a></td><td align="right">04-Jan-2021 12:31  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0223">sn.0223</a></td><td align="right">04-Jan-2021 12:35  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0224">sn.0224</a></td><td align="right">04-Jan-2021 12:39  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0225">sn.0225</a></td><td align="right">04-Jan-2021 12:43  </td><td align="right"> 16K</td></tr>
<tr><td><a href="sn.0226">sn.0226</a></td><td align="right">04-Jan-2021 12:48  </td><td align="right"> 16K</td></tr>
<tr><td><a href="sn.0227">sn.0227</a></td><td align="right">04-Jan-2021 12:52  </td><td align="right"> 16K</td></tr>
<tr><td><a href="sn.0228">sn.0228</a></td><td align="right">04-Jan-2021 12:56  </td><td align="right"> 16K</td></tr>
<tr><td><a href="sn.0229">sn.0229</a></td><td align="right">04-Jan-2021 13:00  </td><td align="right"> 16K</td></tr>
<tr><td><a href="sn.0230">sn.0230</a></td><td align="right">04-Jan-2021 13:04  </td><td align="right"> 16K</td></tr>
<tr><td><a href="sn.0231">sn.0231</a></td><td align="right">04-Jan-2021 13:08  </td><td align="right"> 16K</td></tr>
<tr><td><a href="sn.0232">sn.0232</a></td><td align="right">04-Jan-2021 13:13  </td><td align="right"> 16K</td></tr>
<tr><td><a href="sn.0233">sn.0233</a></td><td align="right">04-Jan-2021 13:17  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0234">sn.0234</a></td><td align="right">04-Jan-2021 13:21  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0235">sn.0235</a></td><td align="right">04-Jan-2021 13:25  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0236">sn.0236</a></td><td align="right">04-Jan-2021 13:29  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0237">sn.0237</a></td><td align="right">04-Jan-2021 13:35  </td><td align="right"> 17K</td></tr>
<tr><td><a href="sn.0238">sn.0238</a></td><td align="right">04-Jan-2021 13:40  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0239">sn.0239</a></td><td align="right">04-Jan-2021 13:44  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0240">sn.0240</a></td><td align="right">04-Jan-2021 13:48  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0241">sn.0241</a></td><td align="right">04-Jan-2021 13:52  </td><td align="right"> 18K</td></tr>
<tr><td><a href="sn.0242">sn.0242</a></td><td align="right">04-Jan-2021 13:56  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0243">sn.0243</a></td><td align="right">04-Jan-2021 14:00  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0244">sn.0244</a></td><td align="right">04-Jan-2021 14:04  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0245">sn.0245</a></td><td align="right">04-Jan-2021 14:09  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0246">sn.0246</a></td><td align="right">04-Jan-2021 14:13  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0247">sn.0247</a></td><td align="right">04-Jan-2021 14:17  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0248">sn.0248</a></td><td align="right">04-Jan-2021 14:21  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0249">sn.0249</a></td><td align="right">04-Jan-2021 14:25  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.0250">sn.0250</a></td><td align="right">04-Jan-2021 14:29  </td><td align="right"> 19K</td></tr>
<tr><td><a href="sn.last">sn.last</a></td><td align="right">04-Jan-2021 19:37  </td><td align="right"> 23K</td></tr>
<tr><th colspan="3"><hr></th></tr>
</table>
</body></html>"#;
}
